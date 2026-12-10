//! The owner-approved scenarios (2026-09-30; `script_vm` and
//! `weapon_holdings` 2026-10-01; the `dialogue_…` three 2026-10-02;
//! `blank_cells_name_nothing` proposed 2026-10-02; `saves_round_trip`
//! 2026-10-02; the I31 co-op ten 2026-10-03; `scene_mode` 2026-10-17;
//! `old_saves_load` and `bump_files` proposed 2026-10-28; `stale_stamps_load`
//! proposed 2026-10-30), by the names approved.
//! What each checks and how to re-pin: `docs/TESTS.md`.

use approved_tests::{discovery, hash_left_to_merge, module_source, pinned_hash};
use sim::determinism::{PINNED_TICKS, Setup};

/// The full determinism run (`kjk sim determinism`): every way agrees,
/// the run exercises the built level (the door opens), and the final hash
/// is the one both workflows pin, unless a bump file leaves it to the
/// merge (`bumps/README.md`).
#[test]
fn sim_determinism() {
    let pinned = pinned_hash().expect("the workflows pin one hash");
    let left = hash_left_to_merge().expect("the bump files read");
    let report = sim::determinism::run(&Setup::pinned(), PINNED_TICKS);
    let ground = &report.ground;
    println!(
        "final {}; B {}/{} C {}/{} D {}/{} E {:?} F {} G {}/{} unexpected {:?}; door opened {:?}, {} asks",
        report.final_hash,
        report.fresh_equal,
        report.total,
        report.reversed_equal,
        report.ticks,
        report.loaded_equal,
        report.loaded_total,
        report.replay.as_ref().map(|hash| hash.short()),
        report.other_seed_differs,
        report.rollbacks_matched,
        report.rollbacks,
        report.rollbacks_unexpected,
        ground.door_opened_at,
        ground.asks,
    );
    assert!(report.fresh_same(), "B: a fresh world went another way");
    assert!(report.reversed_same(), "C: the seat order changed a step");
    assert!(report.loaded_same(), "D: the loaded save went another way");
    assert!(report.replay_same(), "E: the replay went another way");
    assert!(
        report.other_seed_differs,
        "F: the hash does not see the seed"
    );
    assert!(
        report.rollbacks_unexpected.is_empty(),
        "G: rollbacks from ticks {:?} did not match as expected",
        report.rollbacks_unexpected
    );
    assert!(
        ground.door_opened_at.is_some(),
        "the pilot never opened the proving ground's door: the run no longer exercises door states"
    );
    if !left.is_empty() {
        println!("the pin is left to the merge: {}", left.join(", "));
        return;
    }
    assert_eq!(
        report.final_hash.to_string(),
        pinned,
        "the final hash is not the pinned one: a determinism bug, or a change on purpose, said in a bump file (bumps/README.md)"
    );
}

/// The synthetic collision probes, and, when `.env` names a KOTOR install,
/// the module probes on `end_m01aa` (`kjk collision probes k1 end_m01aa`).
#[test]
fn collision_probes() {
    let synthetic = collision::probes::synthetic();
    for probe in &synthetic.0 {
        println!(
            "{} {}",
            if probe.pass { "ok  " } else { "FAIL" },
            probe.name
        );
    }
    assert!(!synthetic.0.is_empty());
    assert_eq!(synthetic.failed(), 0, "synthetic probes failed");

    let module = "end_m01aa";
    let source = match module_source(&discovery(), vfs::Game::Kotor1, module) {
        Ok(source) => source,
        Err(why) => {
            println!("module probes skipped: {why}");
            return;
        }
    };
    let clip = collision_odyssey::built_in_clip("k1", module).expect("the built-in clip parses");
    let mut built = collision_odyssey::build_module(
        &source,
        module,
        clip.as_ref(),
        &collision_odyssey::BuildOptions::default(),
    )
    .expect("end_m01aa builds");
    let area = &built.module.areas[built.area];
    let (probes, facts) = collision_odyssey::probes::module(
        &built.module,
        area,
        &built.surfaces,
        &mut built.collision,
    );
    for probe in &probes.0 {
        println!(
            "{} k1 {module} {}",
            if probe.pass { "ok  " } else { "FAIL" },
            probe.name
        );
    }
    println!(
        "k1 {module}: {} traces, {:.2} µs each, answers digest {}",
        facts.traces, facts.trace_us, facts.traces_digest
    );
    assert_eq!(probes.0.len(), 5);
    assert_eq!(probes.failed(), 0, "module probes failed");
}

/// `surfacemat.2da`'s grass column read per material, and the made-up
/// walls, footprints and navigation meshes beside it (no installs needed;
/// proposed 2026-10-08; the funnel past a gate between two blocks' corners
/// 2026-10-28). The rooms whose drawn triangles are left out of the level
/// (`rooms_out_of_sight`, the Jedi council corridor) were added and
/// approved 2026-11-15. The placeables' drawn shapes, the furniture edge walls,
/// the low benches (issue 442) and the steep faces left out of a clip were
/// approved 2026-11-16.
#[test]
fn surface_probes() {
    probed("surfaces", &collision_odyssey::probes::probes(), 22);
}

/// `audio::probes`: a stereo signal through the code that fills the sound
/// device's stream, for made-up devices of 1 to 8 channels, at 44.1 kHz and
/// 48 kHz, in floats and in 16-, 24- and 32-bit integers (issue 402).
#[test]
fn sound_device_layouts() {
    probed("sound device", &audio::probes::device_layouts(), 45);
}

/// `bink::probes`: the movie decoder's parts, without a movie. The Huffman
/// trees are whole, bits are read least significant first, both inverse
/// DCTs give what their definitions give, a header's audio track reads, and
/// headers other than Bink 1 revision "i" with DCT audio are refused.
/// Approved 2026-11-23.
#[test]
fn bink_decoder_parts() {
    probed("bink decoder", &bink::probes::probes(), 11);
}

fn near(what: &str, measured: f32, expected: f32, tolerance: f32) {
    assert!(
        (measured - expected).abs() <= tolerance,
        "{what}: measured {measured}, JA's {expected} (± {tolerance})"
    );
}

/// `ragdoll::probes` on bodies made there (docs/RAGDOLLS.md).
#[test]
fn ragdoll_physics() {
    let probes = ragdoll::probes::all();
    for probe in &probes {
        println!(
            "{} {}: {} ({})",
            if probe.pass { "ok  " } else { "FAIL" },
            probe.name,
            probe.expect,
            probe.measured
        );
    }
    assert_eq!(probes.len(), 11);
    assert!(
        probes.iter().all(|probe| probe.pass),
        "ragdoll probes failed"
    );
}

/// `loose::probes` on rigs made there (docs/RAGDOLLS.md, "Robes and
/// capes"): the solver of robes and capes through a spin, a flip, hanging
/// upside down, a hard stop and a teleport, on a chain and on a tree, and
/// a chain kept out of capsules that move through it. Four probes hold the
/// faults that once left a robe flared or bunched in play: a capsule over a
/// pinned root, a point outside its maximum distance, a turn of the placed
/// node that the bones undo, and a spin of the trunk inside a still
/// skeleton. One more checks that a target can hang straight down, and
/// one that a chain leans along a wind and hangs straight without one,
/// one that the wind's gusts keep it moving, one that they change
/// smoothly while the wind turns, and one that a blast of air throws it.
/// Another hangs a strip of hair on the strand solver through a spin and
/// a flip. It
/// prints what one body's solve costs on this machine and
/// does not judge it.
#[test]
fn loose_parts() {
    let probes = loose::probes::all();
    for probe in &probes {
        println!(
            "{} {}: {} ({})",
            if probe.pass { "ok  " } else { "FAIL" },
            probe.name,
            probe.expect,
            probe.measured
        );
    }
    let cost = loose::probes::cost(2400);
    println!(
        "cost: {} points and {} capsules, {:.1} ns per point per substep, {:.1} µs per body per frame at 60 frames a second",
        cost.points, cost.capsules, cost.per_point_substep_ns, cost.per_body_frame_us
    );
    assert_eq!(probes.len(), 28);
    assert!(
        probes.iter().all(|probe| probe.pass),
        "loose part probes failed"
    );
}

/// `kjk move measure` with the stand-in animation lengths: JA's numbers
/// (docs/MOVEMENT.md).
#[test]
fn movement_measures() {
    let m = sim::measure::measure(&sim::motion::AnimTable::stand_in());

    // Speeds, units/s: the mean over the last second held. Walking, JA's
    // client sends 64 of 127.
    let speed = |name: &str| {
        m.speeds
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no {name} speed"))
    };
    for (name, expected) in [
        ("run", 250.0),
        ("walk", 250.0 * 64.0 / 127.0),
        ("backward", 187.5),
        ("strafe", 250.0),
        ("diagonal", 250.0),
        ("crouched", 125.0),
        ("backward walk", 250.0 * 64.0 / 127.0),
    ] {
        let s = speed(name);
        println!(
            "{name}: mean {:.2}, top {:.2}, 95% at {} ms",
            s.mean, s.top, s.rise_ms
        );
        near(name, s.mean, expected, 0.05);
    }
    near(
        "run: 95% of top speed (ms)",
        speed("run").rise_ms as f32,
        144.0,
        0.0,
    );

    // Jumps: JA's steps written out, and every jump the same.
    println!("JA's jump: apex {:.3} units, {} ms", m.ja_apex, m.ja_air_ms);
    near("JA's apex (units)", m.ja_apex, 33.68, 0.005);
    assert_eq!(m.ja_air_ms, 600, "JA's time in the air");
    let jumps: Vec<&str> = m.jumps.iter().map(|jump| jump.name).collect();
    assert_eq!(jumps, ["standing", "running", "held"], "one flight each");
    for jump in &m.jumps {
        near(jump.name, jump.apex, m.ja_apex, 0.01);
        assert_eq!(jump.air_ms, 600, "{}: ms in the air", jump.name);
    }
    near(
        "running jump (units along)",
        m.jumps[1].distance,
        150.0,
        0.5,
    );

    // Steps: 18 units climbed, 18.2 blocked.
    for step in &m.steps {
        let climbs = step.rise <= 18.0;
        assert_eq!(step.walked_up, climbs, "a step of {} units", step.rise);
        assert_eq!(
            step.step_event, climbs,
            "the step event at {} units",
            step.rise
        );
    }

    // Slopes: WALKABLE_NORMAL_Z 0.7 is 45.57°; 44° is walked, 45.6° slides.
    for slope in &m.slopes {
        let walks = slope.degrees <= 44.0;
        assert_eq!(slope.reached_top, walks, "a ramp of {}°", slope.degrees);
    }

    // A roll at a run: one, as long as BOTH_ROLL_F holds it (to the tick).
    assert_eq!(m.rolls.len(), 1, "one roll");
    let roll = m.rolls[0];
    println!(
        "roll {}..{} ms (BOTH_ROLL_F {} ms), {:.1} units",
        roll.from, roll.to, m.roll_anim_ms, roll.distance
    );
    near(
        "roll (ms)",
        (roll.to - roll.from) as f32,
        m.roll_anim_ms as f32,
        8.0,
    );

    // Drops: a hard landing (the fall event) from 63 units; from 65 the
    // player is in the air long enough to play the in-air animation.
    for drop in &m.drops {
        assert_eq!(
            drop.fall_event,
            drop.height >= 63.0,
            "the fall event off {} units ({})",
            drop.height,
            drop.keys
        );
        let in_air = drop.legs.iter().any(|(_, name)| *name == "BOTH_INAIR1");
        assert_eq!(
            in_air,
            drop.height >= 65.0,
            "in the air off {} units",
            drop.height
        );
    }

    // The 43-unit tunnel: crouched all the way through, standing after.
    assert!(m.tunnel.stays_crouched_inside, "stood up in the tunnel");
    assert!(m.tunnel.standing_at_end, "still crouched after the tunnel");
}

/// Every rig timeline's sharpest jolt stays under its ceiling. Needs JA
/// and KOTOR installs and `--features rig` (kjk's library, Bevy).
#[test]
fn timeline_jolt_ceilings() {
    #[cfg(not(feature = "rig"))]
    println!("timeline_jolt_ceilings skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    rig::jolt_ceilings();
}

/// Who holds which weapon model as a play scene's world changes
/// (`kjk_game::holdings::probes`): a seat armed again retires what it held,
/// and no character takes a retired weapon when the world starts over in
/// the same scene (a joined player's swap). Needs `--features rig` (the
/// game's library, Bevy); no installs.
#[test]
fn weapon_holdings() {
    #[cfg(not(feature = "rig"))]
    println!("weapon_holdings skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    {
        let checks = kjk_game::holdings::probes();
        for check in &checks {
            let mark = if check.ok { "ok  " } else { "FAIL" };
            println!("{mark} {}: {}", check.name, check.detail);
        }
        let failed: Vec<&str> = checks.iter().filter(|c| !c.ok).map(|c| c.name).collect();
        assert!(checks.len() >= 6, "probes went missing");
        assert!(failed.is_empty(), "holdings probes failed: {failed:?}");
    }
}

/// Humanoid feet planted on slopes, ledges, drawn floors, and while walking up
/// and down a ramp (`kjk_game::foot_plant_probes::probes`). Needs `--features
/// rig` (the game's library, Bevy); install-free checks run without game files.
#[test]
fn foot_planting() {
    #[cfg(not(feature = "rig"))]
    println!("foot_planting skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("foot plant", &kjk_game::foot_plant_probes::probes(), 13);
}

/// 3D head and neck look toward speakers and nearby players
/// (`kjk_game::head_look_probes::probes`). Needs `--features rig`;
/// install-free checks run without game files.
#[test]
fn head_looking() {
    #[cfg(not(feature = "rig"))]
    println!("head_looking skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("head look", &kjk_game::head_look_probes::probes(), 15);
}

/// Gait catch-up, scripted fade-in/out blending, and conversation root turns
/// (`kjk_game::transition_probes::probes`). Needs `--features rig`; install-free
/// checks run without game files.
#[test]
fn transition_blends() {
    #[cfg(not(feature = "rig"))]
    println!("transition_blends skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed(
        "transition snaps",
        &kjk_game::transition_probes::probes(),
        12,
    );
}

/// The fight's grunts (`kjk_game::grunts::probes`): the odds, the lines,
/// and each character's grunts kept `combat.grunts.gap_ms` apart, a gap
/// started only by a grunt heard (#265). Needs `--features rig`; no installs.
#[test]
fn grunts() {
    #[cfg(not(feature = "rig"))]
    println!("grunts skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("grunts", &kjk_game::grunts::probes(), 7);
}

/// Where a disruptor's beam aims from (`kjk_game::shot_fx::probes`). A
/// companion leading the party aims its beam from its crosshair line, the
/// line the sim shoots along, and not from its eye. Needs `--features
/// rig`; no installs (proposed 2026-11-20, awaiting approval).
#[test]
fn disruptor_beams() {
    #[cfg(not(feature = "rig"))]
    println!("disruptor_beams skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("disruptor beams", &kjk_game::shot_fx::probes(), 1);
}

/// Which lines of a computer's conversation show a camera feed
/// (`kjk_game::terminal::feed_probes`). A line shows the feed only while a
/// placed camera films it (camera angle 6 and still playing or paused by a
/// script). Once it finishes and waits for replies, or with no placed
/// camera, the computer's screen shows with its replies even when the
/// entry has no text. Needs `--features rig`; no installs (proposed
/// 2026-11-25, awaiting approval).
#[test]
fn computer_camera_feeds() {
    #[cfg(not(feature = "rig"))]
    println!("computer_camera_feeds skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed(
        "computer camera feeds",
        &kjk_game::terminal::feed_probes(),
        7,
    );
}

/// The photo camera (`kjk_game::photo_mode::camera_probes`): it moves at
/// 3, 12 and 0.75 metres a second, reaches its speed in 0.2 seconds and
/// stops in 0.2 seconds from any speed, zooms between 15 and 100 degrees, tilts up to 45 degrees, stops
/// short of straight up and down as the follow camera does, and looks
/// slower the more it is zoomed. It takes a shot whose pitch is a whole
/// turn off as the shot looks. It stays within 40 metres of the player's
/// character and within the box round the area's rooms grown by 2 metres,
/// sliding along either limit. A shot past a limit, such as a cutscene's
/// far from the character, does not jump, and the camera goes no farther
/// out from it. Needs `--features rig`; no installs
/// (proposed 2026-11-24, awaiting approval).
#[test]
fn photo_camera() {
    #[cfg(not(feature = "rig"))]
    println!("photo_camera skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("photo camera", &kjk_game::photo_mode::camera_probes(), 18);
}

/// Report capture and `camera.txt` (`kjk_game::report::probes`): `camera.txt`
/// records the live `SceneCamera` pose across all four yaw quadrants and
/// positive/negative pitch without `scene::fly` overwriting it with stale
/// `FlyCamera` angles. Needs `--features rig`; no installs.
#[test]
fn report_camera() {
    #[cfg(not(feature = "rig"))]
    println!("report_camera skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("report", &kjk_game::report::probes(), 13);
}

/// Both blades of a double-bladed lightsaber whose blade nodes share one
/// name (`kjk_game::weapons::blade_probes`). Lightsaber Hilt Variety names
/// all eight blade nodes of its double-bladed hilts `plane239`, and kjk
/// built only the upper blade for them. A made-up hilt with eight blade
/// nodes of one name builds two blades, one up and one down. With K1
/// installed, `w_dblsbr_001` with its blade nodes renamed in memory builds
/// the same two blades as with its own names. A blade core that a mod
/// ships with its hilt, with no self-illumination and a decal texture,
/// glows at full light (the Schematic Lightsaber Mod's cores; proposed
/// 2026-11-25, awaiting approval). A made-up crossguard hilt builds its
/// main blade and a side blade for each of its two side nodes, each side
/// blade along its own node and as long as its own box, lit with the main
/// blade (Crazy34's crossguard lightsabers; proposed 2026-11-26, awaiting
/// approval). Needs `--features rig`
/// (proposed 2026-11-21, awaiting approval).
#[test]
fn double_blades_sharing_a_name() {
    #[cfg(not(feature = "rig"))]
    println!(
        "double_blades_sharing_a_name skipped: run with --features rig (builds the game's library)"
    );
    #[cfg(feature = "rig")]
    probed("saber blades", &kjk_game::weapons::blade_probes(), 6);
}

/// How a holstered lightsaber hangs from its belt loop
/// (`kjk_game::hilt_stow::probes`, also `kjk sim probes --only hilt_stow`).
/// The nearest a segment comes to a tapered capsule is within 1 mm of a
/// brute-force search's. Made-up hilts measure as their boxes are: a single
/// hilt 25 cm long is tied 2.5 cm below its upper end and turned so its
/// thinner side faces the body, and a crossguard's side blades are turned
/// fore and aft. With K1, TSL or JA installed, every lightsaber hilt of the
/// games is measured from its own mesh, none takes the fallback shape, and
/// only the double-bladed ones measure as staffs. A slim body, heavy
/// armour, K1's Jedi robe and TSL's Jedi robe each get a belt loop on each
/// hip, outside the capsules of the hips and the thigh in the rest pose.
/// On those bodies, each hilt's belt loop and lean are fitted to the skin's
/// triangles in the rest pose: a single or short hilt stands at most 3 cm
/// off the skin as a mean along its length, and a staff at most 6 cm.
/// On those bodies, K1's single, short and double-bladed hilts hang at
/// rest at least their own radius clear of the hips, the thigh and a
/// staff's shin while the thigh swings from 30 degrees back to 60
/// degrees forward, without a jump in the pose up to 90 degrees.
/// On K1's slim body, a hilt swings on its loop through a made-up run
/// by at least 3 degrees and within its cone, keeps its own radius clear
/// of the body, settles below half a degree a second within 1.5 seconds
/// of the stop and of being put on the belt, stays within 1 degree of rest
/// at idle, and ends within 1.5 degrees of the same place at 30, 60, 144
/// and 240 frames a second. A staff's upper end stays at most 16 cm above
/// its loop, and a crossguard's side blades stay within 15 degrees of
/// fore and aft.
/// Needs `--features rig` (proposed 2026-11-29, awaiting approval).
#[test]
fn hilt_stow() {
    #[cfg(not(feature = "rig"))]
    println!("hilt_stow skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("hilt stow", &kjk_game::hilt_stow::probes(), 18);
}

/// A walker at a dung heap (`sim::motion::prop_step_probes::heap_probes`).
/// From the ground, the heap's non-walkable flank is an upright wall,
/// though it rises gently with no step. A walker run straight at it stops
/// at its foot, one run slantwise slides along the foot, and one standing
/// on the heap's top walks across a rise on it. No installs (proposed
/// 2026-11-20, awaiting approval).
#[test]
fn heap_flank_stops_a_walker() {
    probed(
        "heap flank",
        &sim::motion::prop_step_probes::heap_probes(),
        3,
    );
}

/// Which bolt hits leave a burn (`kjk_game::bolt_hits::probes`). A bolt
/// leaves a burn when it is a critical hit, a Power Blast, a Sniper Shot or
/// the killing shot, or deals at least 15% of the target's maximum
/// vitality. Any other bolt leaves a burn only when the body's last bolt
/// burn was laid at least 500 ms before. A hit on a bare head never leaves a
/// burn. A hit on an armoured head (a droid's, or a helmet such as a Sith
/// trooper's or a Mandalorian's) burns as a hit on the chest does. A body
/// with no maximum vitality counts no hit as heavy. Two hits in
/// one snapshot are gated one after the other. A pistol's burn is small, a
/// rifle's larger and a Power Blast's the largest. A hit is matched to the
/// shooter's bolt drawn in the last 250 ms whose line passes nearest the hit
/// location, if it passes within 1.5 m. A bolt already more than one tick's
/// flight past the hit location missed and is never matched. That line is
/// the bolt as drawn, leaving the gun and joining its own way. The hit's
/// light sits where the line passes the hit location. Needs `--features
/// rig`; no installs (proposed 2026-11-18, awaiting approval).
#[test]
fn bolt_hits() {
    #[cfg(not(feature = "rig"))]
    println!("bolt_hits skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("bolt hits", &kjk_game::bolt_hits::probes(), 16);
}

/// The burns bolts leave on bodies (`kjk_game::body_marks::probes`). A mark
/// keeps a triangle that crosses its depth window and drops one wholly in
/// front of it. A lightsaber's mark on a curved strip keeps no triangle
/// farther than its reach from the hit across the blade, and keeps a
/// triangle that crosses its whole depth window. A bolt burn's flash is near white when
/// laid, red at 300 ms and gone at 600 ms. Its embers glow until 3500 ms.
/// Its burn stays whole until 6000 ms and fades out by 8000 ms. A body keeps
/// at most 6 bolt burns: a seventh takes the place of the oldest bolt burn,
/// never of a lightsaber mark, and never of a burn on another body. A bolt's
/// line meets a body's front before its back. A line that meets the head
/// first leaves no burn. A bolt burn at the neck covers neither the head's
/// mesh nor a triangle skinned to the head. A bolt as drawn that passes
/// beside the body is moved to pass through its aim point, so it burns the
/// side it came from, even when the aim point lies behind the body's middle.
/// A line that meets nothing, moved or not, puts the burn on the skin
/// nearest a point 0.3 m from the chest toward the shooter that is not the
/// head's. A droid, with no hit location nodes, is aimed at the chest its
/// movement state gives, and its burn goes on its front at that height. Needs `--features rig`; no installs (proposed
/// 2026-11-18, awaiting approval).
#[test]
fn bolt_burns() {
    #[cfg(not(feature = "rig"))]
    println!("bolt_burns skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("bolt burns", &kjk_game::body_marks::probes(), 11);
}

/// A bolt burn on armour (`kjk_game::body_marks::armour_probes`). The Sith
/// trooper (`g_sithtroop01`) is loaded as the scene loads it and posed at
/// rest, and a pistol's bolt strikes its chest from the front. The burn is
/// made on at least one drawn mesh of its body model, never of its head, and
/// every triangle of the burn lies within 5 cm of the armour. Needs
/// `--features rig`; without a K1 install the check is skipped (proposed
/// 2026-11-18, awaiting approval).
#[test]
fn armour_burns() {
    #[cfg(not(feature = "rig"))]
    println!("armour_burns skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed(
        "armour burns",
        &kjk_game::body_marks::armour_probes::probes(),
        1,
    );
}

/// The firing motion (`kjk_game::recoil::probes`): each shot pushes a gun
/// back along its barrel and lifts its muzzle. At the hip the push is the
/// wield's reference push (a blaster pistol 5 cm and 3°, a blaster rifle
/// 8 cm and 1.2°) times the gun's kick rule against the reference gun's,
/// from half to twice. A gun held like a rifle is pushed back less the
/// further it is raised, down to 2.5 cm fully raised. The push is exactly
/// nothing 1.5 seconds after a lone shot, and no 8 ms step moves it by more
/// than the share of its own push that one step of its rise covers. The
/// gun-side collar bone turns back, a rifle's chest turns, and a pistol's
/// forearm and upper arm follow. Each turn is 0 before the shot and
/// exactly 0 once the wield's settle time has passed, and its size follows
/// the gun's kick, from half to twice the wield's reference gun. A pair
/// moves only the side that fired. Rapid fire, even 40 ms apart, never
/// passes a single shot's peak and keeps the same peaks for 5 seconds. No
/// 8 ms step moves a bone by more than a quarter of its peak, or by more
/// than 3°. A dead or unarmed body does not move, and the body looked
/// through in first person turns no bone. From the third shot of a streak
/// with no gap over 1100 ms, the chest leans 4° forward within 300 ms. It
/// holds the lean until 1100 ms after the last shot and straightens over
/// the next 400 ms, with no 8 ms step over 0.2°. A new streak starts with
/// no lean, and the body looked through does not lean. On a posed KOTOR
/// body, a rifle shot never takes the support hand more than 1 cm further
/// from its grip, moves the shoulder back rather than up, moves the muzzle
/// back more than up, and moves it sideways no more than half as far as
/// back. A right-hand shot of a pair leaves the left gun within 3 mm. A
/// fully raised rifle, its stock at the shoulder and the cheek resting on
/// it, comes within 3 cm of the head before a shot and stays at least 1 cm
/// from it through the shot, and the right eye stands above the rifle
/// within 4 cm of its barrel. The support hand's palm stays within 1 cm of
/// its grip on a raised rifle aimed level, 10 degrees up and 10 degrees
/// down, through a shot. On the same rifle aimed the same three ways, each
/// forearm stays no more than 1.6 cm inside the chest's mesh through a shot, and the arms stay
/// at least 1 cm from the head. A fully raised blaster rifle's stock stands within 3 cm of the
/// gun-side shoulder joint's height and in front of it, and every point of the
/// rifle stays at least 8 cm from that joint and the upper arm's bone
/// through a shot, and at the shot's peak the shoulder joint goes back at
/// least 60% as far as the stock. The lowest ring of the head's neck stays
/// joined to the body's collar, moving no more than 5 mm off it, with the
/// rifle raised and aimed the same three ways through a shot and with the
/// head turned 60 degrees to each side. Every K1 gun model of its own
/// shape, raised on Carth's body and on a player woman's (`pfbal`, head
/// `pfha01`) and fired once, stays at least 1 cm from the head; a gun at
/// the shoulder points within 0.1 degrees of its target, with its stock's
/// rear end in front of the shoulder joint, neither forearm more than 1.5 cm
/// into the chest, and the trigger elbow no higher than the shoulder. Pressing or letting go of [Aim] around a
/// rifle shot never makes the firing motion alone move the muzzle more than
/// 2 cm in a step. A rifle fired once a second breathes as a body that does
/// not fire. Needs `--features rig`; the posed checks need JA and KOTOR
/// installed (proposed 2026-11-17, changed 2026-11-18, awaiting approval).
#[test]
fn firing_motion() {
    #[cfg(not(feature = "rig"))]
    println!("firing_motion skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("firing motion", &kjk_game::recoil::probes(), 31);
}

/// The aim pose (`kjk_game::aim_pose_probes`): a body raising its gun to
/// aim follows the sim's raise with no step larger than a tenth of the
/// way, each wield's gun hand stands 15 to 30 cm below the eyes, a walking body's
/// feet keep the walk, and another character holds its gun up for 600 ms
/// after a shot. Presses and releases of [Aim] and of a charge during a
/// pistol's or a rifle's shot never make the gun hand jump, and the fade
/// that smooths a change of the guns' state hides no jump of a torso bone
/// larger than 45°. A Sniper Shot's sight shows only while it is steadied.
/// While the watched character aims, the third-person camera comes in to
/// 80% of its range, moves out to 130% of its shoulder offset and narrows
/// its field of view to 75%, over the raise's 200 ms with no frame moving it
/// more than 15% of the way. The sim's crosshair line stays on the camera
/// throughout. In first person only the field of view narrows.
/// Needs `--features rig`; the pose checks need JA installed (proposed
/// 2026-11-17).
#[test]
fn aim_pose() {
    #[cfg(not(feature = "rig"))]
    println!("aim_pose skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("aim pose", &kjk_game::aim_pose_probes::probes(), 11);
}

/// The equip page's attack and damage lines (`kjk_game::character::probes`)
/// count what combat counts: Strength or Dexterity, upgrade dice, damage
/// bonuses and damage of other types, and the fists in an empty right hand.
/// Needs `--features rig`; no installs (proposed and approved 2026-11-16).
/// The `equip_numbers_double_weapon` check was proposed on 2026-11-17. A
/// double weapon shows a line for each end, the main hand's and the off
/// hand's, with Master Two-Weapon Fighting at 0 and -2.
#[test]
fn equip_numbers() {
    #[cfg(not(feature = "rig"))]
    println!("equip numbers skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("equip numbers", &kjk_game::character::probes(), 5);
}

/// A guest's look in co-op (`kjk_game::sim_host::look_probes`): a guest
/// driving a companion whose view carries a pitch delta, and the host
/// leading through such a companion, each reach the view's pitch limit both
/// ways. Needs `--features rig`; no installs.
#[test]
fn coop_look() {
    #[cfg(not(feature = "rig"))]
    println!("coop_look skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("look", &kjk_game::sim_host::look_probes(), 3);
}

/// The world held after an install until its area can be drawn
/// (`kjk_game::sim_host::loading_hold_probes`, also `kjk sim probes --only
/// "loading hold"`). An install not yet looked at holds the world, no
/// install holds nothing, an area a renderer has not drawn holds it, and
/// so does the next install. Without a renderer the world goes on at once,
/// and an area never drawn holds it for the longest wait and no more.
/// Needs `--features rig`; no installs (proposed 2026-11-15, issue 410,
/// not yet approved).
#[test]
fn loading_hold() {
    #[cfg(not(feature = "rig"))]
    println!("loading_hold skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed(
        "loading hold",
        &kjk_game::sim_host::loading_hold_probes(),
        2,
    );
}

/// A save loaded in place while a menu or the lost box holds the world
/// (`kjk_game::solo_reload_probes`, also `kjk sim probes --only "solo
/// reload"`). The install's message reaches the host's own client after
/// the host committed it. The client still gets the level, loads, and the
/// world goes on. Needs `--features rig`; no installs (proposed
/// 2026-11-22, issue 643, not yet approved).
#[test]
fn reload_while_held() {
    #[cfg(not(feature = "rig"))]
    println!("reload_while_held skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("solo reload", &kjk_game::solo_reload_probes(), 1);
}

/// Persistent async step queue (`kjk_game::sim_worker::queue_probes`,
/// also `kjk sim probes --only "sim worker queue"`). Bit-exact async vs
/// sync parity, break and proving-ground transition cuts returning
/// unstepped actions in FIFO order, save-checkout draining, live
/// talk streaming while checked in, and direct step-thread publishing
/// for co-op hosts with notice ordering. Needs `--features rig`; no installs
/// (proposed 2026-11-28, awaiting approval).
#[test]
fn sim_worker_queue() {
    #[cfg(not(feature = "rig"))]
    println!("sim_worker_queue skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("sim worker queue", &kjk_game::sim_worker::queue_probes(), 8);
}

/// Monotonic `ViewClock` interpolation for async sim presentation
/// (`kjk_game::sim_host::view_clock_probes`, also `kjk sim probes --only "view clock"`).
/// Verifies monotonic render time under slow/burst ticks, no extrapolation with
/// `view_held_frames`, safe equal-`time_ms` handling across paused ticks,
/// slow-motion/pause invariance, queue-mode leave/re-enter continuity,
/// saturated slow-sim pacing, `ViewMode` state transitions, frame-cadence pacing,
/// hitches that do not hold the picture back, caught-up pacing, frames that
/// alternate between waiting and not waiting, rate-independent
/// `in_flight_ms`, and host-level `sim_host::advance` latency when
/// `Snapshot::time_ms` diverges from `rate.time_ms(tick)`.
/// Needs `--features rig`; no installs (proposed 2026-11-28, awaiting approval).
#[test]
fn view_clock() {
    #[cfg(not(feature = "rig"))]
    println!("view_clock skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("view clock", &kjk_game::sim_host::view_clock_probes(), 17);
}

/// The headgear a conversation hides (`kjk_game::headgear::probes`): a DLG
/// that sets `UnequipHItem` hides each line's speaker's and listener's head
/// item until the conversation ends, as KOTOR 2's executable does; one
/// without it hides none. Needs `--features rig`; no installs (approved
/// 2026-11-16).
#[test]
fn conversation_hides_headgear() {
    #[cfg(not(feature = "rig"))]
    println!(
        "conversation_hides_headgear skipped: run with --features rig (builds the game's library)"
    );
    #[cfg(feature = "rig")]
    probed("headgear", &kjk_game::headgear::probes(), 1);
}

/// Object and item names as the screens show them
/// (`kjk_game::dialogue_view::name_probes`). The player's tokens are filled
/// in, so TSL's "<FullName>'s Kolto Tank" on Peragus and its
/// "<FullName>'s Starport Visa" show the player's name. A gender's pair
/// takes the player's word, and braced notes and an item's sort key are
/// left out. A token in another case ("<fullname>") is not one, as in both
/// games' executables. Without a player the tokens stand as they are.
/// Needs `--features rig`; no installs (approved 2026-11-11).
#[test]
fn shown_names() {
    #[cfg(not(feature = "rig"))]
    println!("shown_names skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("shown names", &kjk_game::dialogue_view::name_probes(), 7);
}

/// Watching a pazaak match on screen (`kjk::probes::pazaak_watch`, R9a):
/// the host watching the match a guest's companion plays sees its table,
/// and whatever it clicks or keys there sends no move; its Leave and the
/// Leave key stop watching (`Action::Watch` with no player), the player's
/// End Turn is its move, and the host's click on the companion's pazaak
/// icon watches its match; a watcher is told a result in the third person
/// ("Carth won the set."), and a watched player's name not yet known is
/// asked for again. Needs `--features rig` (kjk's library, Bevy); no
/// installs.
/// (proposed 2026-10-15)
#[test]
fn pazaak_watch_view() {
    #[cfg(not(feature = "rig"))]
    println!("pazaak_watch_view skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("pazaak view", &kjk::probes::pazaak_watch(), 6);
}

/// The grass a K1 module's scene is drawn with (`kjk::probes::grass`):
/// Dantooine's courtyard (`danm14aa`) has patches with tufts, placed the
/// same on a second build; the Endar Spire (`end_m01aa`) has none; an area
/// naming a texture the install lacks keeps its grass but no patches. The
/// grass option (`display.grass`, on by default) reads back, and turning it
/// off hides the grass entity and on again shows it, the same entity both
/// times. Needs `--features rig` (kjk's library, Bevy); the scene checks
/// also need a K1 install.
/// (proposed 2026-10-07)
#[test]
fn grass_in_scenes() {
    #[cfg(not(feature = "rig"))]
    println!("grass_in_scenes skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("grass in scenes", &kjk::probes::grass(), 3);
}

/// A danglymesh's spring and the area's wind (`kjk::probes::dangly`), as
/// the executables run them: a still area has no wind, a windy one's noise
/// cells stay within 0 to 0.963 and its gusts turn it within its limits; a
/// still mesh stays at rest and in a wind leans its tip downwind, its root
/// pinned; a walk leaves its tip behind while its
/// pinned root (constraint 0) stays, a turn swings the tip no further than
/// its box (`displacement × (1 − constraint/255)` per axis), and a jump of
/// more than 5 m snaps it back to rest. Needs `--features rig`.
/// (proposed 2026-11-03)
#[test]
fn dangly_spring() {
    #[cfg(not(feature = "rig"))]
    println!("dangly_spring skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("dangly spring", &kjk::probes::dangly(), 7);
}

/// A head held level over a leaning spine with a weapon out
/// (`kjk::probes::straightened`), on a skeleton made here: a node beside
/// the head that no standing clip keys (a woman's lower neck), which the
/// pose turns afresh each frame but never moves, posed alike 2000 times at
/// 400 fps, is set alike every frame and stays on the chest (each frame's
/// straightening once built on the last, a shoulder drawn metres out at a
/// high frame rate: issue 238), and with the weapon away it stands at rest.
/// Needs `--features rig`; no installs.
/// (proposed 2026-11-09)
#[test]
fn held_node_straightened() {
    #[cfg(not(feature = "rig"))]
    println!("held_node_straightened skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("held node straightened", &kjk::probes::straightened(), 5);
}

/// A companion whose template no module of the session ships, drawn from
/// what the party table keeps of it (`kjk::probes::kept_companion`, issue
/// 309). A creature with no `appearance.2da` row keeps nothing. Dark side
/// Bastila's template ships only in the Temple Summit. Placed on the Star
/// Forge from her kept appearance and worn items, she is drawn with the
/// same models as the Temple Summit draws her with, and keeps her
/// portrait from the Temple Summit (`kept_companion_portrait`). Needs
/// `--features rig`; the K1 checks need a K1 install, else they are skipped.
/// (proposed 2026-11-11) A lightsaber that only the Star Forge ships, kept
/// in her hand, is drawn on the Temple Summit only when its template is
/// read from the Star Forge (`kept_module_weapon_drawn`, proposed
/// 2026-12-06, awaiting approval).
#[test]
fn kept_companion_drawn() {
    #[cfg(not(feature = "rig"))]
    println!("kept_companion_drawn skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("kept companion drawn", &kjk::probes::kept_companion(), 4);
}

/// A character's look follows its alignment as both executables dress one
/// (`kjk::probes::alignment_looks`, issue 330). The dark steps start at 40,
/// 30, 20 and 10. A bare body darkens at 30 in KOTOR and at 40 in KOTOR 2,
/// and only KOTOR 2 wears a head's `alttexture`. With a K1 install, the
/// reporter's player takes the dark faces of `heads.2da` while its clothes
/// stay, its bare body takes `texaevil`, and its portrait the darkest
/// `portraits.2da` column. With a TSL install, the player's face is its
/// `alttexture` at neutral and its darkest one at 5, its bare body dark at
/// 40, Atton's face dark at 35, a Twi'lek's head its `alttexture`, and the
/// portrait the darkest. A creature placed dark wears its dark face on
/// every textured mesh of its head. Needs `--features rig`; a check whose
/// install is missing is skipped. (proposed and approved 2026-11-12)
#[test]
fn alignment_looks() {
    #[cfg(not(feature = "rig"))]
    println!("alignment_looks skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("alignment looks", &kjk::probes::alignment_looks(), 4);
}

/// A creature the scene cannot draw is named with the reason
/// (`kjk::probes::undrawn_creature`). With a K1 install, Bib Surool is drawn
/// from his own template in Javyar's Cantina (`tar_m03ae`). A look of an
/// `appearance.2da` row past the table's end is not drawn, and the reason
/// names that row. Needs `--features rig`; without a K1 install both checks
/// are skipped. (proposed and approved 2026-11-12)
#[test]
fn undrawn_creature_named() {
    #[cfg(not(feature = "rig"))]
    println!("undrawn_creature_named skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed(
        "undrawn creature named",
        &kjk::probes::undrawn_creature(),
        2,
    );
}

/// The rooms a fight's light reaches (`kjk::probes::fight_rooms`), on rooms
/// made in the test. A VIS link one way counts both ways, and a room that
/// is only seen is linked with every room. In an area with no VIS file
/// every room is linked with every room. A light's mask keeps it out of
/// the rooms not linked with its own, and rooms past the 128th are always
/// reached. Over stacked floors a light is in the room whose floor is under
/// it. Over a pit it is in the smallest room whose bounds hold it, not in a
/// room far below. Outside every room it is in none. Needs `--features
/// rig`; no installs. (proposed 2026-11-11; the check without a VIS file
/// approved 2026-11-24)
#[test]
fn fight_light_rooms() {
    #[cfg(not(feature = "rig"))]
    println!("fight_light_rooms skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("fight light rooms", &kjk::probes::fight_rooms(), 7);
}

/// The rooms the camera is in for the room culling
/// (`kjk::probes::camera_rooms`), on rooms made in the test. Over a floor
/// the camera is in that floor's room. Against a wall, over no floor, it
/// is in every room with a floor whose bounds hold it, so a camera in the
/// wall between two rooms shows what both rooms see. A sky's bounds do not
/// count. Outside every room it is in none, and every room shows. Needs
/// `--features rig`; no installs. (proposed 2026-11-15, #464; a fifth check
/// proposed 2026-11-23, #638)
#[test]
fn camera_rooms() {
    #[cfg(not(feature = "rig"))]
    println!("camera_rooms skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("camera rooms", &kjk::probes::camera_rooms(), 5);
}

/// What the capsule shadows send the shader (`kjk::probes::capsule_shadows`),
/// on capsules and lights made in the test. A droid's box casts as a
/// capsule along its longest side. The sphere sent for a character holds
/// all its capsules. A light that only brightens the ambient casts no
/// shadow, and neither does a lamp out of reach. A fight's light casts only
/// when fight lights cast, and a bolt's line counts toward its reach. A
/// crate gets a box, but a small canister, a large hull, a body lying
/// down and a junk pile that fills little of its box do not. A block fills
/// all of its box, and a cylinder standing up about 78% of it. A box is
/// placed and turned by its placeable's root. The sphere a point must lie
/// in to trace any character holds every character's reach. A light at a
/// body's skin, such as a welding torch's sparks, does not cast that
/// body's shadow. A lamp sees a character when the line from the lamp is
/// clear, or when the lamp hangs more than 2 m over the chest and the line
/// from 2 m over the chest under it is clear. Needs `--features rig`; no
/// installs. (proposed 2026-11-11; the junk pile and the fill added for
/// #328; approved 2026-11-12; the lamp's sight added 2026-11-12, approved
/// on 2026-11-16)
#[test]
fn capsule_shadows() {
    #[cfg(not(feature = "rig"))]
    println!("capsule_shadows skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("capsule shadows", &kjk::probes::capsule_shadows(), 13);
}

/// The lights of lasting script effects (`kjk::probes::stacked_effect_lights`),
/// on effects made in the test. Eleven copies of one effect stacked on a
/// creature, as eleven conversations leave the damaged HK-47's sparks in
/// TSL's Ebon Hawk, give one light for each of the effect's models. Two
/// different effects on one creature keep a light each, and so do effects
/// with no key. An effect's end model keeps its own light. A hidden copy
/// gives no light, and a copy that glows is preferred to one that does not.
/// Needs `--features rig`. It reads no installs. (proposed 2026-12-05 for
/// https://github.com/kjk-engine/kjk/issues/1025, approved on 2026-12-05)
#[test]
fn stacked_effect_lights() {
    #[cfg(not(feature = "rig"))]
    println!("stacked_effect_lights skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed(
        "stacked effect lights",
        &kjk::probes::stacked_effect_lights(),
        6,
    );
}

/// A lighting bake's fingerprint (`kjk_game::bake_fingerprint::probes`),
/// on fingerprints made here. A fingerprint written as the text of its
/// file reads back the same. The same fingerprint lets the game take the
/// whole bake. Other placeables let it take the lightmaps alone. Other
/// rooms, or another format, refuse the bake. Needs `--features rig`; no
/// installs (approved 2026-11-23).
#[test]
fn lighting_fingerprints() {
    #[cfg(not(feature = "rig"))]
    println!("lighting_fingerprints skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed(
        "lighting fingerprints",
        &kjk_game::bake_fingerprint::probes::probes(),
        2,
    );
}

/// A lighting bake's exact lines (`kjk_game::bake_fingerprint::probes`,
/// `exact_probes`), on rooms, models and fingerprints made here. A
/// fingerprint with exact lines reads back the same, and kjk v0.21.0's
/// reader reads the same area, format and digests from it. A lightmap's
/// digest stays the same when its mesh is split, reordered, renamed, moved
/// to another node at the same places, or joined by meshes without a baked
/// lightmap. It changes when a corner or the room moves by 1 cm or a
/// lightmap coordinate by 1/1000. Each lightmap falls back by itself, a sky
/// model replaced leaves the bake whole, and an area where no lightmap
/// matches is not baked. A placeable added before the others leaves their
/// baked light under their old numbers, and one turned in place loses its
/// own. Needs `--features rig`; no installs (proposed 2026-11-26).
#[test]
fn lighting_fingerprints_by_lightmap() {
    #[cfg(not(feature = "rig"))]
    println!(
        "lighting_fingerprints_by_lightmap skipped: run with --features rig (builds the game's library)"
    );
    #[cfg(feature = "rig")]
    probed(
        "lighting fingerprints by lightmap",
        &kjk_game::bake_fingerprint::probes::exact_probes(),
        4,
    );
}

/// The stored fill's files and numbers (`kjk_game::stored_fill::probes`).
/// A word `@<map>:<texel>` and a lightmap's line read back, and the texel
/// 513 of a map 512 texels wide is the middle of the second texel of the
/// second row. The lightmaps `stored.txt` names read back in lower case.
/// The backdrop made from a stored lightmap is each colour at half, with
/// an alpha of 255. A room with no fill and no floor keeps its level.
/// Needs `--features rig`; no installs (approved 2026-11-23).
#[test]
fn stored_light_fill() {
    #[cfg(not(feature = "rig"))]
    println!("stored_light_fill skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed(
        "stored light fill",
        &kjk_game::stored_fill::probes::probes(),
        3,
    );
}

/// The placeables' baked light (`kjk_game::placeable_light::probes`), on
/// meshes and files made here. A triangle 2 m on its short sides is split
/// until no edge is longer than 0.5 m, and it still covers 2 square
/// metres. A small triangle is kept as it is. The game reads a vertex's
/// light with the fill of the stored texel its word names, and `@`
/// repeats the last texel. A line whose model is not the placeable's, and
/// a line with fewer vertices than it says, are not kept. A file of the
/// old format, or of another area, is not read. Needs `--features rig`; no
/// installs (approved 2026-11-23).
#[test]
fn placeable_light_sets() {
    #[cfg(not(feature = "rig"))]
    println!("placeable_light_sets skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed(
        "placeable light sets",
        &kjk_game::placeable_light::probes::probes(),
        4,
    );
}

/// The lighting download (`kjk_game::lighting_bakes::probes`), on
/// manifests, game folders and zips made here. A KOTOR 1 and a KOTOR 2
/// manifest read back, and malformed ones do not. A download installs when
/// at least one area matches the player's files fully or partly. The
/// check's key changes with a mod's texture and not with a voice line. An
/// install refuses a zip of the wrong size or BLAKE3, unpacks into the
/// store, replaces the last install whole, is left alone by the store's
/// gc, and refuses a zip with a file outside the areas' folders. A refusal
/// names the mods that replace the room files of the areas that differ.
/// The second manifest reads back. A refresh adds the exact lines and
/// keeps every byte of `manifest.txt` and what kjk v0.21.0 reads in each
/// `fingerprint.txt`. Needs `--features rig`; no installs (approved
/// 2026-11-23; the fifth probe, `a_refusal_names_the_mods_that_differ`,
/// proposed 2026-11-26; the gate of one area, the second manifest and the
/// refresh proposed 2026-11-26).
#[test]
fn lighting_downloads() {
    #[cfg(not(feature = "rig"))]
    println!("lighting_downloads skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed(
        "lighting downloads",
        &kjk_game::lighting_bakes::probes::probes(),
        7,
    );
}

/// How the viewer takes a lighting bake (`kjk_game::viewer::bake_probes`).
/// Of an area's sets, one the game may take whole wins over one whose
/// placeables differ, and of two alike the later wins. The stored fill
/// adds to the lamps' light in linear light. A texel darker than its floor
/// is raised to the floor, and a brighter one keeps its own light. Needs
/// `--features rig`; no installs (approved 2026-11-23).
#[test]
fn lighting_bake_in_the_viewer() {
    #[cfg(not(feature = "rig"))]
    println!(
        "lighting_bake_in_the_viewer skipped: run with --features rig (builds the game's library)"
    );
    #[cfg(feature = "rig")]
    probed(
        "lighting bake in the viewer",
        &kjk_game::viewer::bake_probes::probes(),
        3,
    );
}

/// How the viewer takes a lighting bake with exact lines
/// (`kjk_game::viewer::bake_probes`, `fit_probes`), on sets, fits and
/// placeables made here. A room lightmap whose PNG does not fit the
/// player's rooms, and one that a mod adds or renames, is drawn at its
/// stored light with no fill. A backdrop the bake left alone is kept as it
/// is. An area where no baked lightmap matches is not baked. A placeable
/// that a mod adds first leaves the others their baked light under their
/// old numbers, and a placeable turned in place loses its own. Needs
/// `--features rig`; no installs (proposed 2026-11-26).
#[test]
fn lighting_bake_by_lightmap_in_the_viewer() {
    #[cfg(not(feature = "rig"))]
    println!(
        "lighting_bake_by_lightmap_in_the_viewer skipped: run with --features rig (builds the game's library)"
    );
    #[cfg(feature = "rig")]
    probed(
        "lighting bake by lightmap in the viewer",
        &kjk_game::viewer::bake_probes::fit_probes(),
        3,
    );
}

/// The sets `kjk lighting pack` takes into the lighting download
/// (`kjk::probes::lighting_pack`), on folders of bakes made here. The pack
/// takes the files the game loads from each finished set `b`. It leaves
/// out set `a`, a set with no fingerprint, and a set baked with the stored
/// backdrop before `stored.txt`. For an area that several modules share,
/// it ships the set of the module that gives their settings. Two modules
/// the list does not tie together, or a set of an old format, stop the
/// pack. Needs `--features rig`; no installs (approved 2026-11-23).
#[test]
fn lighting_pack_sets() {
    #[cfg(not(feature = "rig"))]
    println!("lighting_pack_sets skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("lighting pack sets", &kjk::probes::lighting_pack(), 3);
}

/// TSL's rain and snow held round the camera (`kjk::probes::weather`): the
/// six copies stand on a hexagon of 4.5 m round the camera's ground point,
/// one ahead, one behind and four at the sides 5 m higher, turning with the
/// camera; a particle is folded into the 10 m square round the camera; with
/// the weather systems over a rainy area of a wet and a dry room the copies
/// are out in the wet one, gone in the dry one and back outside, and after
/// the rain stops still out 5.9 s on and gone at 6 s; and TSL's Dxun landing
/// rains (with dry and wet rooms), Telos's polar area snows, each with its
/// model's emitters all moved by the wind, and K1's Dantooine courtyard has
/// no weather. The lightning: a storm at chance 100 strikes every 5 to 10 s
/// over 600 s (from a flash's end), both flashes (clips 1 to 3, within 9.9 m
/// aside and 10 m up) and distant thunder, and never at chance 0; with the
/// storm's systems the flash's light stands 20 m round the player + its
/// offset in the colour its clip keys, held in the shared light list, gone after,
/// each flash counted with close thunder and the rest with distant; indoors
/// nothing; and TSL's `fx_lightning01` (radius 20, multiplier 100, three
/// keyed clips) and its four thunder sounds load, K1 playing no thunder.
/// Needs `--features rig` (kjk's library, Bevy); the area checks skip a game
/// that is not installed.
/// (proposed 2026-10-08)
#[test]
fn weather_in_scenes() {
    #[cfg(not(feature = "rig"))]
    println!("weather_in_scenes skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("weather in scenes", &kjk::probes::weather(), 10);
}

/// How many particles an emitter keeps (`kjk::probes::particle_limits`): the
/// count its stream holds (birth rate plus random birth rate, times life,
/// and the one being born), 1051 for a downpour of 150 a second living 7,
/// 1 with no births, the 4096 frame guard for particles that never die, and
/// no more than that guard; an emitter's own limit is the peak over its rest
/// values and clips (a fountain a clip keys on), and an explosion keeps at
/// least its whole burst (birth rate 1 when none is set), never past the
/// guard. The same probes check how emitters draw and fire: a world-z quad
/// stands on world z turned to the camera's side (upside down for an
/// upside-down camera), a particle-direction quad is long along its
/// particle's heading, a quad's picture stands upright (its v climbs from
/// foot to head), and a `detonate` at a loop's last frame is passed
/// once as the clip wraps, not as it first begins. And as the executable
/// moves them: a bouncing particle is turned back off what it meets, slowed
/// by its bounce coefficient, and lies there once slow; one is born within
/// half its emitter's spread, as fast as its velocity up or down by its
/// random one; a way into a body's capsule meets it at its skin. Needs
/// `--features rig` (kjk's library, Bevy).
/// (proposed 2026-10-08; birth and bounce 2026-10-23; upright 2026-11-02;
/// approved 2026-11-12)
#[test]
fn particle_limits() {
    #[cfg(not(feature = "rig"))]
    println!("particle_limits skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("particle limit", &kjk::probes::particle_limits(), 28);
}

/// A room clip a script plays (`PlayRoomAnimation`) in a module's scene
/// outside minigames (`kjk::probes::script_room_clips`): TSL's Peragus `103per` with
/// the sim playing `scriptloop01` on `103pert` since 0 ms, stepped 2 s,
/// plays that clip on the room and its puffs' emitters have particles
/// (their birth rate keyed by the clip alone); no other room plays a
/// script's clip. Needs `--features rig`
/// (kjk's library, Bevy); skips without a TSL install.
/// (proposed 2026-10-07)
#[test]
fn script_room_clips() {
    #[cfg(not(feature = "rig"))]
    println!("script_room_clips skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("script room clips", &kjk::probes::script_room_clips(), 1);
}

/// Every fight of the playthrough, a `fight` goal's and any goal's fight
/// back, by one rule (`kjk::probes::chase`, `kjk sim probes --only "harness
/// chase"`): on the arena, a blade swings at a foe within the sim's swing,
/// stepping in beyond its creatures' reach and standing within it; a foe out
/// of the swing that no way leads to, or that the walk to it arrived short
/// of, is gone at straight, never swung at from where the walk ended (the
/// Dantooine ruins' guard droids); a gun fires at a foe it sees within its
/// reach, and from where it stands at one no way leads to; a walk left from
/// a chase is planned again for the target a script then has the player
/// strike (`walk_for`: Peragus's shift console). Needs `--features
/// rig` (kjk's library); no installs.
/// (proposed 2026-10-13)
#[test]
fn harness_chase() {
    #[cfg(not(feature = "rig"))]
    println!("harness_chase skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("harness chase", &kjk::probes::chase(), 17);
}

#[cfg(feature = "rig")]
mod rig {
    use super::discovery;

    /// The ceiling per timeline (m/s²): the top jolt measured on 2026-09-30
    /// (in the comment: node, seconds) plus about a tenth. Peaks that are
    /// JA's own data are allowed where they are, with a small margin: the
    /// staff's `BOTH_A7_KICK_B` (the foot snaps to full extension in one
    /// frame, as Ghoul2 plays it) and the melee kick's like it.
    const CEILINGS: &[(&str, f32)] = &[
        ("showcase", 2_900.0),   // 2 635 rfoot_g 6.885
        ("acrobatics", 5_400.0), // 4 840 lfoot_g 19.340, a cartwheel landing
        ("specials", 2_300.0),   // 2 040 rhand_g 5.285
        ("defense", 3_900.0),    // 3 510 rhand_g 7.300
        ("force", 2_200.0),      // 1 952 rhand_g 8.650
        ("staff", 7_700.0),      // 7 574 rfoot_g 27.500, BOTH_A7_KICK_B
        ("dual", 4_800.0),       // 4 293 lhand_g 6.300
        ("reactions", 2_400.0),  // 2 167 lhand_g 4.100
        ("melee", 7_700.0),      // 7 571 rfoot_g 8.300, the kick
        ("styles", 4_000.0),     // 3 611 rhand_g 10.270
        ("gestures", 1_600.0),   // 1 415 head_g 15.500
        ("look", 2_600.0),       // 2 326 rfoot_g 16.400
    ];

    pub fn jolt_ceilings() {
        let discovery = discovery();
        for game in [vfs::Game::JediAcademy, vfs::Game::Kotor1] {
            if discovery.get(game).is_none() {
                println!(
                    "timeline_jolt_ceilings skipped: {} not found (set {} in .env)",
                    game.key(),
                    game.env_var()
                );
                return;
            }
        }
        let mut over = Vec::new();
        for timeline in kjk::rig_measure::timelines() {
            let notes = kjk::rig_measure::notes(&discovery, timeline)
                .unwrap_or_else(|error| panic!("{timeline}: {error}"));
            let jolts = kjk::rig_measure::jolts(&notes);
            assert!(!jolts.is_empty(), "{timeline}: no jolts measured");
            let (node, peak, at) = jolts
                .iter()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .cloned()
                .expect("checked above");
            let ceiling = CEILINGS
                .iter()
                .find(|(name, _)| name == timeline)
                .map(|(_, ceiling)| *ceiling);
            let named = ceiling.map_or("none: a new timeline needs one".to_string(), |c| {
                format!("{c:.0}")
            });
            println!("{timeline}: top jolt {peak:.0} m/s² ({node} at {at:.3} s), ceiling {named}");
            if ceiling.is_none_or(|ceiling| peak > ceiling) {
                over.push(format!(
                    "{timeline} {peak:.0} ({node} at {at:.3} s), ceiling {named}"
                ));
            }
        }
        assert!(over.is_empty(), "jolts over their ceilings: {over:?}");
    }
}

/// The saber animation audit's checks (`kjk::anim_audit::checks`) on frames
/// made here. A hilt held 0.10 m from its hand in every frame passes. The
/// same hilt slipping to 0.15 m in one frame gives a Grip of 0.05 m. A state
/// that holds it 0.10 m off, in a case that held it 0.08 m off elsewhere,
/// gives 0.02 m. A blade 0.05 m deep in the torso gives a self-cut of 0.05 m
/// with the reference blade clear, and 0 with the reference blade as deep. A
/// blade through the head counts from each head's own bone. A blade turning
/// 360 degrees in 0.25 s gives a large spin. A growing blade is not
/// measured. A drawn blade 0.2 m from the sim's gives a gap of 0.2 m in
/// contact and none outside it. A staff's off hand 0.2 m from its hilt line
/// gives a two-hands value of 0.2 m. A hand jolted 0.25 m for one frame gives
/// 800 m/s2. A hand moving 0.4 m/s after a fast first 0.3 s gives a
/// stillness of 0.4 m/s. In a held block, the stillness is the gripping
/// hand's speed in the chest's own frame. A hand that walks and turns with
/// the chest gives 0. Two frames at the same moment give no NaN. The reference is scaled by
/// the arms' length, not the torso's.
///
/// The audit's script (`kjk::anim_audit::cases`) gets a lead-in wherever its
/// blade would be put away. A case's run is cut into its states without the
/// lead-ins. A state without a lit blade is not measured, except the
/// holster. MDA rows are judged against the JA floor
/// (`kjk::anim_audit::report::floor`). A JA-rules value that moves by 0.1%
/// of its limit or less is run-timing noise. Failing rows under MDA's rules
/// are listed before those under JA's rules. A state that falls back to
/// JA's sequence, or loses a check, counts as worse against an earlier run.
/// The state `attack_stand` stands for 2 s and then attacks for 1.2 s, so it
/// needs no lead-in. A swing begins at a frame whose sim torso plays a start
/// or an attack, after a frame that plays none of a start, an attack and a
/// transition. A blade that turns 30 degrees and moves its tip 0.5 m in each
/// of the 4 steps after a swing's first frame, and then 90 degrees and 2 m in
/// each step, gives a swing-start-turn of 120 degrees and a swing-start-travel
/// of 2 m, when the Movie Duels reference's blade stays still. A reference
/// that turns 20 degrees in each step leaves 40 degrees, and one that turns
/// 40 degrees in each step leaves 0. The same frames give 0 when no swing
/// begins in them or when the blade is growing, and a swing that begins 50 ms
/// before the state's end sums 2 steps. A swing that begins on the state's
/// first frame is counted when the frame before the state is given. A blade
/// that turns 20 degrees in each of the 4 steps after the drawn body starts
/// to play another sequence than the sim's gives a stance-entry-turn of 80
/// degrees. A move that starts to cut while the drawn blade is 0.2 m from the
/// sim's gives a cut-start-gap of 0.2 m, while contact-gap is 0.5 m for the
/// same frames. The start checks are floored by their JA-rules values as
/// contact-gap is, and a JA-rules value of 0 leaves the design limit.
/// Two runs that begin differently but draw the same stepped frames measure
/// the same. The audit has 13 checks. A drawn tip 0.2 m from the sim's tip
/// in `stand` gives a blade-agreement of 0.2 m. The same frames in `attack`
/// give no blade-agreement value, and a growing blade gives 0. An MDA
/// blade-agreement of 0.12 m fails against a JA-rules value of 0.07 m and
/// passes against one of 0.12 m. Needs `--features rig` (kjk's library); no
/// installs.
#[test]
fn anim_audit_checks() {
    #[cfg(not(feature = "rig"))]
    println!("anim_audit_checks skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    {
        audit::checks();
        audit::scale();
        audit::states();
        audit::floor();
        audit::swings();
        audit::stepped();
    }
}

#[cfg(feature = "rig")]
mod audit {
    use kjk::anim_audit::cases::{Body, Case, HOLSTER, Rules, SCRIPT, Weapon, label, timeline};
    use kjk::anim_audit::checks::{self, Check, Still, Worst, measure, measure_state};
    use kjk::anim_audit::report::{self, Record, StateRecord};
    use kjk::anim_audit::{Blade, Frame};

    /// The script's run and its states. A fight lasts 8 s after an attack,
    /// so a 2 s lead-in (an attack, then the stance) comes before `stand`,
    /// before `run` (which would end 8 s after the first) and before
    /// `block_walk_l` (8 s after the attack held in `block_stand_aim`). A
    /// frame in a lead-in is in no state. The blade is lit on every frame
    /// but those of `walk` and `holster`, so `walk` is unmeasured and
    /// `holster` is measured. A NaN worst survives `cases.json` and fails.
    pub fn states() {
        let (moves, spans) = timeline(SCRIPT);
        assert_eq!(moves.len(), SCRIPT.len() + 3, "three lead-ins: {moves:?}");
        let labelled = [
            (1000.0, None),
            (2500.0, Some("stand")),
            (5999.0, Some("walk")),
            (7000.0, None),
            (8500.0, Some("run")),
            (19000.0, None),
            (20500.0, Some("block_walk_l")),
            (30500.0, Some("attack_stand")),
            (33199.0, Some("attack_stand")),
            (33200.0, Some(HOLSTER)),
            (36699.0, Some("ignite")),
            (36700.0, None),
        ];
        for (ms, expected) in labelled {
            let found = label(SCRIPT, ms);
            println!("{ms} ms: {found:?}");
            assert_eq!(found, expected, "at {ms} ms");
        }

        // `attack_stand` stands 2 s, then attacks for 1.2 s. It attacks, so
        // it gets no lead-in, and neither does `holster` after it.
        let stand_attack = spans
            .iter()
            .find(|span| span.label == "attack_stand")
            .expect("an attack_stand state");
        assert_eq!(stand_attack.to - stand_attack.from, 3200);
        assert_eq!(stand_attack.from, 30000);

        let unlit = |ms: f64| matches!(label(SCRIPT, ms), Some("walk" | HOLSTER));
        let drawn = frames(1500, |i| {
            if unlit(i as f64 * 25.0) {
                frame(i, false, Vec::new())
            } else {
                held(i)
            }
        });
        let case = case(Rules::Ja, Body::Male);
        let states = case.measured(drawn);
        assert_eq!(states.len(), spans.len());
        for (span, state) in spans.iter().zip(&states) {
            assert_eq!(state.state, span.label);
            assert_eq!(
                state.frames as u64,
                (span.to - span.from) / 25,
                "{}",
                span.label
            );
        }
        // The script's own 30.7 s at 25 ms a frame, the lead-ins' left out.
        let counted: usize = states.iter().map(|state| state.frames).sum();
        assert_eq!(counted, 1228);
        let of = |name: &str| {
            let found = states.iter().find(|state| state.state == name);
            found.unwrap_or_else(|| panic!("no state {name}"))
        };
        let (stand, walk, holster) = (of("stand"), of("walk"), of(HOLSTER));
        println!(
            "stand {} lit, walk {} lit (no lit blade: {}), holster {} lit with {} checks",
            stand.lit_frames,
            walk.lit_frames,
            walk.no_lit_blade,
            holster.lit_frames,
            holster.worst.len()
        );
        assert_eq!(stand.lit_frames, stand.frames);
        assert!(stand.worst.iter().all(|worst| worst.value == 0.0));
        assert!(walk.no_lit_blade && walk.lit_frames == 0 && walk.worst.is_empty());
        assert!(!walk.fallback);
        assert!(!holster.no_lit_blade && holster.lit_frames == 0 && !holster.worst.is_empty());

        // A broken measure's NaN is written to `cases.json`, read back as
        // NaN, and listed in `report.md` as failing.
        let mut states = states;
        states[0].worst[0].value = f32::NAN;
        let record = Record {
            case,
            name: "nan case".to_string(),
            args: Vec::new(),
            env: Default::default(),
            failed: None,
            states,
        };
        let (read, markdown) = written("nan", &[record], report::read);
        let value = read[0].states[0].worst[0].value;
        println!("NaN read back as {value}");
        assert!(value.is_nan());
        assert!(
            markdown.contains("| nan case | stand | grip | NaN |"),
            "{markdown}"
        );
    }

    /// The JA floor (`report::floor`). An MDA row fails only when its value
    /// is over its check's design limit and also over the JA-rules value of
    /// the same check, weapon, body and state plus 5% of the design limit.
    /// A JA-rules row, and an MDA row without a JA-rules value, are judged
    /// by the design limit alone. Grip's design limit is 0.04 m and
    /// ContactGap's is 0.10 m. `report.md` shows each failing row's limit,
    /// design limit and JA value.
    pub fn floor() {
        let record = |name: &str, rules, body, values: &[(Check, f32)]| Record {
            case: case(rules, body),
            name: name.to_string(),
            args: Vec::new(),
            env: Default::default(),
            failed: None,
            states: vec![StateRecord {
                state: "attack".to_string(),
                frames: 1,
                lit_frames: 1,
                no_lit_blade: false,
                fallback: false,
                worst: values
                    .iter()
                    .map(|&(check, value)| {
                        Worst {
                            check,
                            value,
                            ms: 0.0,
                        }
                        .into()
                    })
                    .collect(),
            }],
        };
        let (grip, gap) = (Check::Grip, Check::ContactGap);
        let mut records = vec![
            record("ja", Rules::Ja, Body::Male, &[(grip, 0.03), (gap, 0.40)]),
            record(
                "under",
                Rules::Mda,
                Body::Male,
                &[(grip, 0.04), (gap, 0.40)],
            ),
            record("over", Rules::Mda, Body::Male, &[(grip, 0.05), (gap, 0.41)]),
            record("no ja", Rules::Mda, Body::Female, &[(gap, 0.40)]),
        ];
        report::floor(&mut records);
        let mut failing: Vec<(String, String, f32)> = [Rules::Mda, Rules::Ja]
            .into_iter()
            .flat_map(|rules| report::failing(&records, rules))
            .map(|row| {
                (
                    row.record.name.clone(),
                    row.worst.check.clone(),
                    row.worst.limit,
                )
            })
            .collect();
        failing.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        println!("failing rows with their limits: {failing:?}");
        let expected = [
            ("ja", "contact-gap", 0.10),
            ("no ja", "contact-gap", 0.10),
            ("over", "contact-gap", 0.405),
            ("over", "grip", 0.04),
        ];
        assert_eq!(failing.len(), expected.len(), "{failing:?}");
        for ((name, check, limit), (want_name, want_check, want_limit)) in
            failing.iter().zip(expected)
        {
            assert_eq!((name.as_str(), check.as_str()), (want_name, want_check));
            near(&format!("{name} {check} limit"), *limit, want_limit);
        }

        // The failing rows under MDA's rules come first in `report.md`, and
        // the rows under JA's rules have a section of their own after them.
        let under_mda: Vec<_> = report::failing(&records, Rules::Mda)
            .iter()
            .map(|row| row.record.name.clone())
            .collect();
        assert!(!under_mda.contains(&"ja".to_string()), "{under_mda:?}");
        let (_, markdown) = written("floor", &records, report::read);
        let at = |heading: &str| {
            markdown
                .find(heading)
                .unwrap_or_else(|| panic!("{heading}"))
        };
        let (mda_at, ja_at) = (
            at("## Failing rows under MDA's rules"),
            at("## Failing rows under JA's rules"),
        );
        assert!(mda_at < ja_at, "{markdown}");
        assert!(
            markdown[mda_at..ja_at].contains("| over | attack | contact-gap |")
                && !markdown[mda_at..ja_at].contains("| ja | attack |"),
            "{markdown}"
        );
        assert!(
            markdown[ja_at..].contains("| ja | attack | contact-gap | 0.400 |"),
            "{markdown}"
        );
        assert!(
            markdown.contains("| over | attack | contact-gap | 0.410 | 0.405 | 0.100 | 0.400 |"),
            "{markdown}"
        );
        assert!(
            markdown.contains("| no ja | attack | contact-gap | 0.400 | 0.100 | 0.100 |  | 0 |"),
            "{markdown}"
        );

        // An earlier run's file, written when Grip's limit was 0.03 m, holds
        // a failing Grip of 0.039 m. Read by today's limit of 0.04 m
        // (`report::earlier`), that Grip passed. A Grip of 0.0405 m today
        // fails, so it is reported as failing now, though it rose by less
        // than 5% of the limit.
        let mut old = vec![record("grip", Rules::Mda, Body::Female, &[(grip, 0.039)])];
        old[0].states[0].worst[0].limit = 0.03;
        let (old, _) = written("against", &old, report::earlier);
        near("earlier grip limit", old[0].states[0].worst[0].limit, 0.04);
        let mut new = vec![record("grip", Rules::Mda, Body::Female, &[(grip, 0.0405)])];
        report::floor(&mut new);
        let worse = report::worse(&old, &new);
        println!("worse against the earlier run: {worse:?}");
        assert!(
            worse.len() == 1 && worse[0].ends_with("fails now"),
            "{worse:?}"
        );

        // Under JA's rules a value counts as changed only when it moves by
        // more than 0.1% of its check's design limit. Grip's limit of 0.04 m
        // allows 0.04 mm of run-timing noise.
        let ja_grip = |value: f32| vec![record("ja grip", Rules::Ja, Body::Male, &[(grip, value)])];
        let (noise, moved) = (
            report::worse(&ja_grip(0.154), &ja_grip(0.15403)),
            report::worse(&ja_grip(0.154), &ja_grip(0.1541)),
        );
        println!("JA-rules grip 0.154 to 0.15403: {noise:?}; to 0.1541: {moved:?}");
        assert!(noise.is_empty(), "{noise:?}");
        assert!(
            moved.len() == 1 && moved[0].ends_with("changed under JA's rules"),
            "{moved:?}"
        );

        // A state that now falls back to JA's sequence, and did not before,
        // is worse. So is a check that the earlier run had and this one lacks.
        let swap = |fallback: bool, values: &[(Check, f32)]| {
            let mut records = vec![record("swap", Rules::Mda, Body::Male, values)];
            records[0].states[0].fallback = fallback;
            records
        };
        let (lost_swap, lost_check) = (
            report::worse(&swap(false, &[(grip, 0.01)]), &swap(true, &[(grip, 0.01)])),
            report::worse(
                &swap(false, &[(grip, 0.01), (gap, 0.0)]),
                &swap(false, &[(grip, 0.01)]),
            ),
        );
        println!("lost swap: {lost_swap:?}; lost check: {lost_check:?}");
        assert!(
            lost_swap.len() == 1 && lost_swap[0].ends_with("falls back to JA's sequence now"),
            "{lost_swap:?}"
        );
        assert!(
            lost_check.len() == 1 && lost_check[0].ends_with("contact-gap: no value now"),
            "{lost_check:?}"
        );
        let unchanged = report::worse(&swap(true, &[(grip, 0.01)]), &swap(true, &[(grip, 0.01)]));
        assert!(unchanged.is_empty(), "{unchanged:?}");

        // The swing-start, stance-entry and cut-start checks are floored as
        // ContactGap is, by the higher of the design limit and the JA value
        // plus 5% of the design limit. The design limits are 25 degrees and
        // 0.35 m over the Movie Duels reference, and 0.45 m for CutStartGap.
        // A JA value of 0 leaves the design limit.
        for (check, mda, ja, limit, fails) in [
            (Check::SwingStartTurn, 30.0, Some(10.0), 25.0, true),
            (Check::SwingStartTurn, 24.0, None, 25.0, false),
            (Check::SwingStartTurn, 30.0, Some(28.0), 29.25, true),
            (Check::SwingStartTurn, 29.0, Some(28.0), 29.25, false),
            (Check::SwingStartTravel, 0.4, Some(0.0), 0.35, true),
            (Check::StanceEntryTurn, 26.0, Some(25.0), 26.25, false),
            (Check::StanceEntryTravel, 0.36, None, 0.35, true),
            (Check::CutStartGap, 0.31, Some(0.30), 0.45, false),
            (Check::CutStartGap, 0.47, Some(0.46), 0.4825, false),
            (Check::CutStartGap, 0.5, Some(0.46), 0.4825, true),
            (Check::BladeAgreement, 0.12, Some(0.07), 0.10, true),
            (Check::BladeAgreement, 0.12, Some(0.12), 0.125, false),
        ] {
            let what = format!("{} {mda} against {ja:?}", check.name());
            let mut records = vec![record("mda", Rules::Mda, Body::Male, &[(check, mda)])];
            if let Some(ja) = ja {
                records.push(record("ja", Rules::Ja, Body::Male, &[(check, ja)]));
            }
            report::floor(&mut records);
            near(&what, records[0].states[0].worst[0].limit, limit);
            let failing = report::failing(&records, Rules::Mda).len();
            assert_eq!(failing, usize::from(fails), "{what}");
        }
    }

    /// The fixed-window checks and CutStartGap. `steps` are the turn
    /// (degrees) and the tip's travel (metres) of the blade into each frame
    /// after the first. The blade is 1 m long, and its tip moves along x.
    /// `tweak` changes frame `i` as the case needs.
    fn swinging(steps: &[(f32, f32)], tweak: impl Fn(usize, &mut Frame)) -> Vec<Frame> {
        let steps_into = |i: usize| steps[..i].iter();
        frames(steps.len() + 1, |i| {
            let (angle, x) = steps_into(i)
                .fold((0.0_f32, 0.0_f32), |(angle, x), &(turn, travel)| {
                    (angle + turn, x + travel)
                });
            let (sin, cos) = angle.to_radians().sin_cos();
            let tip = [x, 0.0, 1.0];
            let hilt = [x - cos, -sin, 1.0];
            let mut frame = frame(i, false, vec![blade(hilt, tip, AHEAD, 0.0)]);
            tweak(i, &mut frame);
            frame
        })
    }

    /// The steps of a swing or a stance entry whose first frame is frame 1.
    /// The step into frame 1 is large, to show it is not counted. Then come 4
    /// steps of `window`, the turn and the travel inside the window, and 2
    /// large steps.
    fn steps_after_start(window: (f32, f32)) -> Vec<(f32, f32)> {
        let large = (90.0, 2.0);
        [vec![large], vec![window; 4], vec![large; 2]].concat()
    }

    /// The checks of the start of a swing, of the stance entry and of a cut.
    pub fn swings() {
        let swing = |before: &'static str, after: &'static str| {
            let steps = steps_after_start((30.0, 0.5));
            swinging(&steps, move |i, frame| {
                frame.sim[1] = (if i == 0 { before } else { after }).to_string();
            })
        };
        for (before, after, begins) in [
            ("BOTH_STAND2", "BOTH_S2_S1_T_", true),
            ("BOTH_STAND2", "BOTH_A2_T__BR_", true),
            ("BOTH_R2_T__S1", "BOTH_S2_S1_T_", true),
            ("BOTH_T2_T__R_", "BOTH_A2_R__L_", false),
        ] {
            let frames = swing(before, after);
            let (turn, travel) = if begins { (120.0, 2.0) } else { (0.0, 0.0) };
            let what = format!("{before} to {after}");
            near(
                &format!("swing-start-turn, {what}"),
                worst(&frames, Check::SwingStartTurn),
                turn,
            );
            near(
                &format!("swing-start-travel, {what}"),
                worst(&frames, Check::SwingStartTravel),
                travel,
            );
        }

        // The blade growing is not measured. A swing that begins 50 ms
        // before the last frame sums the 2 steps it has.
        let mut growing = swing("BOTH_STAND2", "BOTH_S2_S1_T_");
        growing
            .iter_mut()
            .for_each(|frame| frame.blades[0].growing = true);
        let short = swing("BOTH_STAND2", "BOTH_S2_S1_T_");
        for (what, frames, turn, travel) in [
            ("growing", &growing[..], 0.0, 0.0),
            ("cut short", &short[..4], 60.0, 1.0),
        ] {
            let (found_turn, found_travel) = (
                worst(frames, Check::SwingStartTurn),
                worst(frames, Check::SwingStartTravel),
            );
            near(&format!("swing-start-turn, {what}"), found_turn, turn);
            near(&format!("swing-start-travel, {what}"), found_travel, travel);
        }

        // The checks count only what the drawn blade adds over the Movie
        // Duels reference. Its blade turns about its tip, so the tip does
        // not move. A reference that turns 20 degrees in each step leaves
        // 40 of the drawn 120 degrees. One that turns 40 degrees in each
        // step is faster than the drawn blade, which then adds nothing.
        for (md_step, turn) in [(20.0, 40.0), (40.0, 0.0)] {
            let md = swinging(&steps_after_start((md_step, 0.0)), |_, _| {});
            let mut frames = swing("BOTH_STAND2", "BOTH_S2_S1_T_");
            for (frame, md) in frames.iter_mut().zip(&md) {
                frame.blades[0].md = Some(md.blades[0].drawn);
            }
            let what = format!("against a reference turning {md_step} degrees a step");
            near(
                &format!("swing-start-turn, {what}"),
                worst(&frames, Check::SwingStartTurn),
                turn,
            );
            near(
                &format!("swing-start-travel, {what}"),
                worst(&frames, Check::SwingStartTravel),
                2.0,
            );
        }

        // A swing that begins on the state's first frame is counted when the
        // frame before the state is given, and not otherwise.
        let whole = swing("BOTH_STAND2", "BOTH_S2_S1_T_");
        for (lead, turn) in [(Some(&whole[0]), 120.0), (None, 0.0)] {
            let worst = measure(
                (lead, &whole[1..]),
                &checks::holds(&whole),
                true,
                Still::Hands,
            );
            let found = worst.iter().find(|w| w.check == Check::SwingStartTurn);
            let what = format!(
                "swing-start-turn from the state's first frame, lead {}",
                lead.is_some()
            );
            near(&what, found.expect("swing-start-turn").value, turn);
        }

        // The drawn body starts to play another sequence than the sim's at
        // frame 1, and its blade turns 20 degrees and moves 0.25 m in each of
        // the next 4 steps.
        let swapped = swinging(&steps_after_start((20.0, 0.25)), |i, frame| {
            frame.swapped = i >= 1;
        });
        near(
            "stance-entry-turn",
            worst(&swapped, Check::StanceEntryTurn),
            80.0,
        );
        near(
            "stance-entry-travel",
            worst(&swapped, Check::StanceEntryTravel),
            1.0,
        );

        // A move starts to cut at frame 2, with the drawn blade 0.2 m from
        // the sim's, and the blades are 0.5 m apart at frame 4.
        let cutting = frames(6, |i| {
            let gap = if i == 4 { 0.5 } else { 0.2 };
            let mut frame = frame(i, i >= 2, vec![blade(AHEAD[0], AHEAD[1], AHEAD, gap)]);
            frame.cuts = i >= 2;
            frame
        });
        near("cut-start-gap", worst(&cutting, Check::CutStartGap), 0.2);
        near(
            "contact-gap, same frames",
            worst(&cutting, Check::ContactGap),
            0.5,
        );
    }

    /// Two runs of one case that draw the same stepped frames measure the
    /// same. The runs begin differently: one draws free frames at 6.8 ms
    /// and 16 ms and its first stepped frame at 25 ms, the other free
    /// frames at 48 ms and 56 ms and its first stepped frame at 75 ms. The
    /// second run draws each stepped moment three times, and every fourth
    /// one 1 ms early. Only the frames on the 25 ms grid are measured, one
    /// for each stepped moment, at that moment. The left hand drifts 2 mm
    /// every 25 ms, so a frame measured at another moment changes the
    /// speeds.
    pub fn stepped() {
        let drifting = |i: usize| moved(held(i), "lhand_g", [0.002 * i as f32, 0.0, 0.0]);
        let at = |frame: Frame, ms: f64| Frame { ms, ..frame };
        let free = |moments: [f64; 2]| moments.map(|ms| at(drifting(0), ms));
        let calm: Vec<Frame> = free([6.8, 16.0])
            .into_iter()
            .chain((1..1400).map(drifting))
            .collect();
        let loaded: Vec<Frame> = free([48.0, 56.0])
            .into_iter()
            .chain((3..1400).flat_map(|i| {
                let early = if i % 4 == 1 { 1.0 } else { 0.0 };
                let frame = at(drifting(i), i as f64 * 25.0 - early);
                [frame.clone(), frame.clone(), frame]
            }))
            .collect();
        let case = case(Rules::Ja, Body::Male);
        let (calm_states, loaded_states) = (case.measured(calm), case.measured(loaded.clone()));
        for (calm, loaded) in calm_states.iter().zip(&loaded_states) {
            assert_eq!(format!("{calm:?}"), format!("{loaded:?}"), "{}", calm.state);
        }
        let kept = kjk::anim_audit::stepped(loaded.clone());
        println!(
            "the loaded run keeps {} of {} frames, from {} ms",
            kept.len(),
            loaded.len(),
            kept[0].ms
        );
        assert_eq!(kept.len(), 1397);
        assert!(kept.iter().all(|frame| frame.ms % 25.0 == 0.0));
        assert_eq!(kept[0].ms, 75.0);
    }

    /// The body every frame stands in, by its KOTOR node, its JA bone and
    /// its place. The reference stands where the drawn body does (scale 1).
    const BODY: [(&str, &str, [f32; 3]); 15] = [
        ("pelvis_g", "pelvis", [0.0, 0.0, 1.0]),
        ("torsoupr_g", "thoracic", [0.0, 0.0, 1.5]),
        ("lthigh_g", "lfemurYZ", [-0.1, 0.0, 0.95]),
        ("rthigh_g", "rfemurYZ", [0.1, 0.0, 0.95]),
        ("lshin_g", "ltibia", [-0.1, 0.0, 0.5]),
        ("rshin_g", "rtibia", [0.1, 0.0, 0.5]),
        ("lfoot_g", "ltalus", [-0.1, 0.0, 0.1]),
        ("rfoot_g", "rtalus", [0.1, 0.0, 0.1]),
        ("lbicep_g", "lhumerus", LEFT_ARM[0]),
        ("lforearm_g", "lradius", LEFT_ARM[1]),
        ("lhand_g", "lhand", LEFT_ARM[2]),
        ("rbicep_g", "rhumerus", RIGHT_ARM[0]),
        ("rforearm_g", "rradius", RIGHT_ARM[1]),
        ("rhand_g", "rhand", HAND),
        // Each head is centred 0.12 m above its bone, `headhook` or
        // `cranium`, which sit at the same height.
        ("headhook", "cranium", [0.0, 0.0, 1.6]),
    ];
    const HAND: [f32; 3] = [0.3, 0.3, 1.0];
    /// Each arm's shoulder, elbow and wrist.
    const LEFT_ARM: [[f32; 3]; 3] = [[-0.2, 0.0, 1.45], [-0.25, 0.15, 1.2], [-0.3, 0.3, 1.0]];
    const RIGHT_ARM: [[f32; 3]; 3] = [[0.2, 0.0, 1.45], [0.25, 0.15, 1.2], HAND];

    /// A blade held out ahead, clear of the body, its hilt in the hand.
    const AHEAD: [[f32; 3]; 2] = [HAND, [0.3, 1.3, 1.0]];

    /// Frame `i` of the standing body, holding the blade out ahead.
    fn held(i: usize) -> Frame {
        frame(i, false, vec![blade(AHEAD[0], AHEAD[1], AHEAD, 0.0)])
    }

    /// The case of the stances off, with a single blade, of `body` under
    /// `rules`.
    fn case(rules: Rules, body: Body) -> Case {
        Case {
            stance: "ja".to_string(),
            weapon: Weapon::Single,
            body,
            rules,
        }
    }

    /// `records` written as `cases.json` and `report.md` into a scratch
    /// folder named by `tag`, then read back by `read`, with the report's
    /// text. The folder is removed.
    fn written(
        tag: &str,
        records: &[Record],
        read: fn(&std::path::Path) -> Result<Vec<Record>, String>,
    ) -> (Vec<Record>, String) {
        let out = std::env::temp_dir().join(format!("kjk-audit-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&out).expect("a scratch folder");
        report::write(&out, records).expect("the report writes");
        let read = read(&out.join(report::CASES)).expect("cases.json reads back");
        let markdown = std::fs::read_to_string(out.join(report::REPORT)).expect("report.md");
        let _ = std::fs::remove_dir_all(&out);
        (read, markdown)
    }

    /// `n` frames, 25 ms apart, each made by `make` from its index.
    fn frames(n: usize, make: impl Fn(usize) -> Frame) -> Vec<Frame> {
        (0..n).map(make).collect()
    }

    /// Frame `i` of the standing body, holding `blades` in its right hand.
    fn frame(i: usize, contact: bool, blades: Vec<Blade>) -> Frame {
        Frame {
            ms: i as f64 * 25.0,
            contact,
            nodes: BODY
                .iter()
                .map(|(node, _, at)| (node.to_string(), *at))
                .collect(),
            ref_nodes: BODY
                .iter()
                .map(|(_, bone, at)| (bone.to_string(), *at))
                .collect(),
            blades,
            ..Frame::default()
        }
    }

    /// A blade drawn from `hilt` to `tip`, JA's from `reference`, and the
    /// sim's `gap` away from the drawn one along x.
    fn blade(hilt: [f32; 3], tip: [f32; 3], reference: [[f32; 3]; 2], gap: f32) -> Blade {
        let shift = |p: [f32; 3]| [p[0] + gap, p[1], p[2]];
        Blade {
            drawn: [hilt, tip],
            reference,
            sim: [shift(hilt), shift(tip)],
            hand: HAND,
            ..Blade::default()
        }
    }

    /// Frame `frame` with its drawn `node` moved `by`.
    fn moved(mut frame: Frame, node: &str, by: [f32; 3]) -> Frame {
        let at = frame.nodes.get_mut(node).expect("a node of the body");
        *at = [at[0] + by[0], at[1] + by[1], at[2] + by[2]];
        frame
    }

    /// The worst of `check` over `frames`, every check applying and the
    /// hands judged against the reference's.
    fn worst(frames: &[Frame], check: Check) -> f32 {
        worst_judged(frames, check, Still::Hands)
    }

    /// The worst of `check` over `frames`, every check applying and Stillness
    /// judged as `still`.
    fn worst_judged(frames: &[Frame], check: Check, still: Still) -> f32 {
        let worst = measure((None, frames), &checks::holds(frames), true, still);
        let found = worst.iter().find(|w| w.check == check);
        found.unwrap_or_else(|| panic!("no {}", check.name())).value
    }

    fn near(what: &str, measured: f32, expected: f32) {
        println!("{what}: {measured:.4} (expected {expected})");
        let tolerance = 0.001 * expected.abs().max(1.0);
        assert!(
            (measured - expected).abs() <= tolerance,
            "{what}: {measured}"
        );
    }

    /// The reference's scale (`checks::scale`) is the drawn arms' length
    /// over the reference's, each arm from the upper arm through the
    /// forearm to the hand. The drawn torso's length plays no part, as
    /// KOTOR's `pelvis_g` sits about 0.3 m above JA's pelvis bone. Drawn
    /// arms half as long again give 1.5. A body without arms gives 1.
    pub fn scale() {
        near("scale, same body", checks::scale(&frames(4, held)), 1.0);
        let high_pelvis = frames(4, |i| moved(held(i), "pelvis_g", [0.0, 0.0, 0.35]));
        near(
            "scale, higher drawn pelvis",
            checks::scale(&high_pelvis),
            1.0,
        );
        let longer = frames(4, |i| {
            let mut frame = held(i);
            for (side, [shoulder, elbow, wrist]) in [("l", LEFT_ARM), ("r", RIGHT_ARM)] {
                let half = |to: [f32; 3]| std::array::from_fn(|k| (to[k] - shoulder[k]) / 2.0);
                frame = moved(frame, &format!("{side}forearm_g"), half(elbow));
                frame = moved(frame, &format!("{side}hand_g"), half(wrist));
            }
            frame
        });
        near(
            "scale, drawn arms 1.5 times as long",
            checks::scale(&longer),
            1.5,
        );
        let armless = frames(4, |i| {
            let mut frame = held(i);
            frame.nodes.retain(|node, _| !node.contains("bicep"));
            frame
        });
        near("scale, no arms", checks::scale(&armless), 1.0);
    }

    pub fn checks() {
        // Grip counts how much farther the drawn hilt is from the hand than
        // in the case's steadiest hold. The hilt held 0.10 m from the hand in
        // every frame passes, wherever the reference holds its own.
        let along_x = |x: f32| {
            [
                [HAND[0] + x, HAND[1], HAND[2]],
                [HAND[0] + x, HAND[1] + 1.0, HAND[2]],
            ]
        };
        let gripped = |x: &dyn Fn(usize) -> f32| {
            frames(4, |i| {
                let [hilt, tip] = along_x(x(i));
                frame(i, false, vec![blade(hilt, tip, AHEAD, 0.0)])
            })
        };
        near(
            "grip, held steady",
            worst(&gripped(&|_| 0.10), Check::Grip),
            0.0,
        );
        // The hilt slips to 0.15 m from the hand in one frame. That is 0.05 m
        // farther than the steadiest hold.
        let slipping = gripped(&|i| if i == 2 { 0.15 } else { 0.10 });
        near("grip, slipping", worst(&slipping, Check::Grip), 0.05);
        // The steadiest hold is the whole case's. A state that holds the hilt
        // 0.10 m off, in a case that held it 0.08 m off elsewhere, counts
        // 0.02 m.
        let case = gripped(&|i| if i == 0 { 0.08 } else { 0.10 });
        let state = &case[1..];
        let in_state = measure(
            (case.first(), state),
            &checks::holds(&case),
            true,
            Still::Hands,
        );
        let grip = in_state
            .iter()
            .find(|w| w.check == Check::Grip)
            .expect("grip");
        near("grip, steadiest hold of the case", grip.value, 0.02);

        // The blade runs through the torso's capsule, which has a radius of
        // 0.16 m about x = y = 0. It is 0.11 m from the axis, so it is 0.05 m
        // deep.
        let deep = [[-0.6, 0.11, 1.25], [0.6, 0.11, 1.25]];
        let cut = |reference| {
            frames(4, |i| {
                frame(i, false, vec![blade(deep[0], deep[1], reference, 0.0)])
            })
        };
        near(
            "self-cut, reference clear",
            worst(&cut(AHEAD), Check::SelfCut),
            0.05,
        );
        near(
            "self-cut, reference as deep",
            worst(&cut(deep), Check::SelfCut),
            0.0,
        );
        // Each head (radius 0.11) is centred 0.12 m above its own bone. The
        // drawn blade runs 0.05 m above the drawn head's centre (z = 1.72),
        // 0.06 m deep. The reference's `cranium` is raised by `raised`, and
        // its blade runs at `height`. The self-cut is what the drawn blade
        // adds over the reference's, so it follows each side's own bone.
        let across = |z: f32| [[-0.6, 0.0, z], [0.6, 0.0, z]];
        let heads = [
            ("bones level, blades level", 0.0, 1.77, 0.0),
            ("cranium 0.2 m higher, its blade as high", 0.2, 1.97, 0.0),
            (
                "cranium 0.2 m higher, its blade at the drawn one's",
                0.2,
                1.77,
                0.06,
            ),
        ];
        for (what, raised, height, expected) in heads {
            let through_head = frames(4, |i| {
                let [hilt, tip] = across(1.77);
                let mut frame = frame(i, false, vec![blade(hilt, tip, across(height), 0.0)]);
                let cranium = frame.ref_nodes.get_mut("cranium").expect("a cranium");
                cranium[2] += raised;
                frame
            });
            near(
                &format!("self-cut, {what}"),
                worst(&through_head, Check::SelfCut),
                expected,
            );
        }

        // A full turn in 0.25 s, ten steps of 36°, the reference still.
        let spun = frames(11, |i| {
            let angle = (i as f32 * 36.0).to_radians();
            let tip = [HAND[0] + angle.cos(), HAND[1] + angle.sin(), HAND[2]];
            frame(i, false, vec![blade(HAND, tip, AHEAD, 0.0)])
        });
        let spin = worst(&spun, Check::Spin);
        println!("spin: {spin:.0} °/s");
        assert!(spin >= 1400.0, "spin {spin}");

        let growing = frames(4, |i| {
            let far = [HAND[0] + 1.0, HAND[1], HAND[2]];
            let blade = Blade {
                growing: true,
                ..blade(far, [far[0], far[1] + 1.0, far[2]], AHEAD, 0.0)
            };
            frame(i, false, vec![blade])
        });
        near("growing grip", worst(&growing, Check::Grip), 0.0);

        let gapped = |contact| {
            frames(4, |i| {
                frame(i, contact, vec![blade(AHEAD[0], AHEAD[1], AHEAD, 0.2)])
            })
        };
        near(
            "gap outside contact",
            worst(&gapped(false), Check::ContactGap),
            0.0,
        );
        near(
            "gap in contact",
            worst(&gapped(true), Check::ContactGap),
            0.2,
        );
        // Blade-agreement is measured only in the states where a stance set
        // plays, and a growing blade is not measured.
        assert_eq!(Check::ALL.len(), 13, "the audit's checks");
        for (label, growing, expected) in [
            ("stand", false, Some(0.2)),
            ("attack", false, None),
            ("stand", true, Some(0.0)),
        ] {
            let apart = frames(4, |i| {
                let blade = Blade {
                    growing,
                    ..blade(AHEAD[0], AHEAD[1], AHEAD, 0.2)
                };
                frame(i, false, vec![blade])
            });
            let worst = measure_state(
                label,
                (None, &apart),
                &checks::holds(&apart),
                true,
                Still::Hands,
            );
            let found = worst.iter().find(|w| w.check == Check::BladeAgreement);
            let what = format!("blade-agreement in {label}, growing {growing}");
            println!("{what}: {found:?}");
            match expected {
                Some(expected) => near(&what, found.expect("blade-agreement").value, expected),
                None => assert!(found.is_none(), "{what}"),
            }
        }
        // A staff along x, 0.2 m from the off hand at (-0.3, 0.3, 1.0),
        // while the reference's passes through that hand.
        let staff = frames(4, |i| {
            let reference = [[0.3, 0.3, 1.0], [-1.3, 0.3, 1.0]];
            frame(
                i,
                false,
                vec![blade([0.3, 0.5, 1.0], [-1.3, 0.5, 1.0], reference, 0.0)],
            )
        });
        near("two hands", worst(&staff, Check::TwoHands), 0.2);

        // The right hand jolted 0.25 m for one frame of 25 ms: 2 × 0.25 m
        // / (0.025 s)² at that frame.
        let jolted = frames(5, |i| {
            let by = if i == 2 { 0.25 } else { 0.0 };
            moved(held(i), "rhand_g", [by, 0.0, 0.0])
        });
        near("pops", worst(&jolted, Check::Pops), 800.0);

        // The left hand rushes 0.2 m every 25 ms (8 m/s) through the state's
        // first 0.3 s, as a pose's entry does, and then moves 0.01 m every
        // 25 ms. The reference's hand is still. Stillness counts only the
        // 0.4 m/s after the first 0.3 s.
        let drifting = frames(20, |i| {
            let by = 0.2 * i.min(12) as f32 + 0.01 * i.saturating_sub(12) as f32;
            moved(held(i), "lhand_g", [by, 0.0, 0.0])
        });
        near("stillness", worst(&drifting, Check::Stillness), 0.4);

        // A held block's gripping hand is judged in the drawn chest's own
        // frame, its place and its turn. In each case the body walks 0.2 m
        // every 25 ms (8 m/s). The chest turns about the upright by the
        // case's angle every 25 ms, and the hand turns with it. The hand
        // also slips by the case's distance every 25 ms against the chest,
        // from the first moment. Only the slip counts. A turn of 0.025 rad
        // every 25 ms is 1 rad/s, and the hand is 0.42 m out from the
        // chest's upright, so a measure in world space would read 0.42 m/s.
        // The reference's hand is still, and it is not used.
        for (name, turn, slip, expected) in [
            ("walks and slips", 0.0, 0.01, 0.4),
            ("walks", 0.0, 0.0, 0.0),
            ("walks and turns", 0.025, 0.0, 0.0),
            ("walks, turns and slips", 0.025, 0.01, 0.4),
        ] {
            let walking = frames(20, |i| {
                let mut frame = moved(held(i), "torsoupr_g", [0.2 * i as f32, 0.0, 0.0]);
                let chest = frame.nodes["torsoupr_g"];
                let angle = turn * i as f32;
                let (sin, cos) = angle.sin_cos();
                let half = (angle / 2.0).sin_cos();
                // The hand's place against the chest before the turn.
                let out: [f32; 3] = std::array::from_fn(|k| {
                    HAND[k] - BODY[1].2[k] + [slip * i as f32, 0.0, 0.0][k]
                });
                let hand = [
                    chest[0] + cos * out[0] - sin * out[1],
                    chest[1] + sin * out[0] + cos * out[1],
                    chest[2] + out[2],
                ];
                frame.chest = Some([0.0, 0.0, half.0, half.1]);
                for blade in &mut frame.blades {
                    blade.hand = hand;
                }
                frame
            });
            near(
                &format!("stillness, held block that {name}"),
                worst_judged(&walking, Check::Stillness, Still::Chest),
                expected,
            );
        }

        // Two frames at the same moment, then a blade of no length, with
        // the blade spinning and the left hand moving. The checks keep a NaN
        // as their worst, so no check may give one here.
        let mut repeated: Vec<Frame> = spun
            .iter()
            .zip(&drifting)
            .map(|(spun, drifting)| Frame {
                nodes: drifting.nodes.clone(),
                ..spun.clone()
            })
            .collect();
        repeated[3].ms = repeated[2].ms;
        repeated[4].blades = vec![blade(HAND, HAND, [HAND, HAND], 0.0)];
        for w in measure(
            (None, &repeated),
            &checks::holds(&repeated),
            true,
            Still::Hands,
        ) {
            println!("repeated moment {}: {}", w.check.name(), w.value);
            assert!(w.value.is_finite(), "{}: {}", w.check.name(), w.value);
        }

        // The held blade alone is clean on every check.
        let steady = frames(4, held);
        for w in measure((None, &steady), &checks::holds(&steady), true, Still::Hands) {
            near(w.check.name(), w.value, 0.0);
        }
    }
}

/// The script VM's probes (`kjk script probes`): programs written here,
/// each instruction family, routine arguments and defaults, deferred
/// code, faults. With a KOTOR install, every compiled script in every
/// layer decodes, writes back byte for byte and calls only routines its
/// `nwscript.nss` declares (`kjk script check`).
#[test]
fn script_vm() {
    passed("script", &script_ncs::probes::all(), 40);

    let discovery = discovery();
    for game in [vfs::Game::Kotor1, vfs::Game::Kotor2] {
        let Some(install) = discovery.get(game) else {
            println!("{}: no install, skipped", game.key());
            continue;
        };
        let index = vfs::DirIndex::of_install(install).expect("the install indexes");
        let base = vfs::resolver::Resolver::base(game, &index, vfs::resolver::TextureQuality::High)
            .expect("the install opens");
        let nss = fmt_odyssey::ResType::NSS;
        let ncs = fmt_odyssey::ResType::NCS;
        let nwscript = base
            .find("nwscript", nss)
            .and_then(|found| found.location.read().ok())
            .expect("nwscript.nss reads");
        let text: String = nwscript.iter().map(|&byte| char::from(byte)).collect();
        let files: Vec<(String, Vec<u8>)> = base
            .every_layer(&index)
            .iter()
            .flat_map(|layer| {
                layer
                    .resources
                    .iter()
                    .filter(|((_, restype), _)| *restype == ncs)
                    .map(move |((name, _), location)| {
                        let bytes = location.read().expect("a script reads");
                        (format!("{}/{name}", layer.name), bytes)
                    })
            })
            .collect();
        let report = script_ncs::probes::install(
            files
                .iter()
                .map(|(name, bytes)| (name.clone(), bytes.as_slice())),
            &text,
        );
        println!(
            "{}: {} scripts, {} routines, {} failures",
            game.key(),
            report.scripts,
            report.routines,
            report.failures.len()
        );
        assert!(
            report.scripts > 1000,
            "{}: too few scripts found",
            game.key()
        );
        assert!(
            report.failures.is_empty(),
            "{}: {:?}",
            game.key(),
            &report.failures[..report.failures.len().min(10)]
        );
    }
}

/// `****` names nothing (`fmt_odyssey::is_blank`), in a 2DA cell and in a
/// layout's room line alike. A module built here from bytes made here: the
/// layout's `****` room is left out, and a placeable whose `placeables.2da`
/// row has `****` for a model gets none, while its neighbour's model reads.
#[test]
fn blank_cells_name_nothing() {
    use asset_odyssey::made::{blank_module, gff, node, resref};
    use asset_odyssey::module::{Kind, ModuleIr};
    use fmt_odyssey::gff::GffValue;
    use fmt_odyssey::twoda::TwoDa;

    for (text, named) in [
        (&b"****"[..], None),
        (b" **** ", None),
        (b"", None),
        (b"  ", None),
        (b"PLC_Chair ", Some("plc_chair")),
    ] {
        let shown = String::from_utf8_lossy(text);
        assert_eq!(fmt_odyssey::named(text).as_deref(), named, "{shown:?}");
    }

    let placeable = |appearance| {
        node(vec![
            ("TemplateResRef", resref("plc")),
            ("Appearance", GffValue::Dword(appearance)),
        ])
    };
    let row = |cells: [&str; 2]| cells.map(|cell| cell.as_bytes().to_vec()).to_vec();
    let placeables = TwoDa {
        columns: vec![b"label".to_vec(), b"modelname".to_vec()],
        row_labels: vec![b"0".to_vec(), b"1".to_vec()],
        cells: vec![row(["chair", "PLC_Chair"]), row(["nothing", "****"])],
        column_separator: b'\t',
        row_separator: b'\t',
    };
    let mut files = blank_module(Vec::new(), &["****", "Room_A"]);
    files.0.insert(
        "area.git".into(),
        gff(
            b"GIT ",
            vec![(
                "Placeable List",
                GffValue::List(vec![placeable(0), placeable(1)]),
            )],
        ),
    );
    files.0.insert("placeables.2da".into(), placeables.write());
    let module = ModuleIr::build("blank", &files).expect("the module builds");
    let area = &module.areas[0];
    let rooms: Vec<&str> = area.rooms.iter().map(|room| room.model.as_str()).collect();
    assert_eq!(rooms, ["room_a"], "the layout's rooms");
    let models: Vec<Option<&str>> = area
        .instances
        .iter()
        .filter(|instance| instance.kind == Kind::Placeable)
        .map(|instance| instance.model.as_deref())
        .collect();
    assert_eq!(models, [Some("plc_chair"), None], "the placeables' models");
}

/// A trigger or placeable made from its template takes its tag, its
/// conversation and its scripts from the template, as both games'
/// executables do. A mod's GIT entry that also writes an empty `Tag`,
/// `Conversation` or `OnEnter` changes none of them (issue 468: a mod's
/// Undercity lost Mission's trigger tag, so she never came). A trigger's own
/// `Tag` that is not empty does not name it either, as KOTOR 2's executable
/// reads no `Tag` from a GIT entry made from a template (Echoes of the
/// Republic's Sleheyron cutscene). It is kept beside, for the playthrough
/// routes. No installs (approved 2026-11-16; changed 2026-11-25, awaiting
/// approval).
#[test]
fn git_entry_keeps_template_fields() {
    use asset_odyssey::made::{blank_module, gff, node, resref};
    use asset_odyssey::module::ModuleIr;
    use fmt_odyssey::gff::GffValue;

    let text = |value: &str| GffValue::String(value.as_bytes().to_vec());
    let entry = |template: &str, tag: &str| {
        node(vec![
            ("TemplateResRef", resref(template)),
            ("Tag", text(tag)),
            ("Conversation", resref("")),
            ("OnEnter", resref("")),
        ])
    };
    let mut files = blank_module(Vec::new(), &["Room_A"]);
    files.0.insert(
        "area.git".into(),
        gff(
            b"GIT ",
            vec![
                (
                    "TriggerList",
                    GffValue::List(vec![entry("trg", ""), entry("trg", "own_tag")]),
                ),
                ("Placeable List", GffValue::List(vec![entry("plc", "")])),
            ],
        ),
    );
    let template = |kind: &[u8; 4], tag: &str| {
        gff(
            kind,
            vec![
                ("Tag", text(tag)),
                ("Conversation", resref("talk")),
                ("OnEnter", resref("k_enter")),
            ],
        )
    };
    files
        .0
        .insert("trg.utt".into(), template(b"UTT ", "trg_tag"));
    files
        .0
        .insert("plc.utp".into(), template(b"UTP ", "plc_tag"));
    let module = ModuleIr::build("blank", &files).expect("the module builds");
    let seen: Vec<String> = module.areas[0]
        .instances
        .iter()
        .map(|instance| {
            format!(
                "{:?} {}{} {} {:?}",
                instance.kind,
                String::from_utf8_lossy(&instance.tag),
                if instance.placed_tag.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", String::from_utf8_lossy(&instance.placed_tag))
                },
                instance.conversation,
                instance.scripts
            )
        })
        .collect();
    let enter = r#"[("OnEnter", "k_enter")]"#;
    assert_eq!(
        seen,
        [
            format!("Placeable plc_tag talk {enter}"),
            format!("Trigger trg_tag talk {enter}"),
            format!("Trigger trg_tag (own_tag) talk {enter}"),
        ],
        "kind, tag, conversation and scripts of each placed object"
    );
}

/// A door made from its template keeps its template's `Tag` in KOTOR 1. It
/// does so when its GIT entry writes an empty `Tag`, as Mission to
/// Sleheyron's `slem49` does, and when the entry writes another tag. A
/// different tag in the entry is kept as the door's `placed_tag`, and the
/// sim's scripts find the door by that tag as well. A door reads its GIT
/// entry's `Tag` in KOTOR 2. In both games the door reads the rest of its
/// GIT entry, such as `Locked` and `Conversation`, over its template. No
/// installs (awaiting approval).
#[test]
fn door_template_tag_follows_game_rule() {
    use asset_odyssey::made::{Files, blank_module, gff, node, resref};
    use asset_odyssey::module::{Kind, ModuleIr, Source};
    use fmt_odyssey::ResType;
    use fmt_odyssey::gff::GffValue;

    struct GameFiles<'a>(&'a Files, bool);
    impl Source for GameFiles<'_> {
        fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
            self.0.read(resref, restype)
        }
        fn exists(&self, resref: &str, restype: ResType) -> bool {
            self.0.exists(resref, restype)
        }
        fn door_tag_from_git(&self) -> bool {
            self.1
        }
    }

    let text = |value: &str| GffValue::String(value.as_bytes().to_vec());
    // Each door's entry locks it and gives it a conversation of its own.
    let door = |template: &str, tag: Option<&str>| {
        let mut fields = vec![
            ("TemplateResRef", resref(template)),
            ("Locked", GffValue::Byte(1)),
            ("Conversation", resref("git_talk")),
        ];
        if let Some(tag) = tag {
            fields.push(("Tag", text(tag)));
        }
        node(fields)
    };
    let mut files = blank_module(Vec::new(), &["room_a"]);
    files.0.insert(
        "area.git".into(),
        gff(
            b"GIT ",
            vec![(
                "Door List",
                GffValue::List(vec![
                    door("utd_empty", Some("")),
                    door("utd_stale", Some("git_tag")),
                    door("utd_bare", None),
                ]),
            )],
        ),
    );
    for (tpl, tag) in [
        ("utd_empty", "VaultDoor"),
        ("utd_stale", "Elevator"),
        ("utd_bare", "BareDoor"),
    ] {
        files
            .0
            .insert(format!("{tpl}.utd"), gff(b"UTD ", vec![("Tag", text(tag))]));
    }

    // Each door's tag, its placed tag, whether it is locked, and its
    // conversation.
    let doors = |from_git: bool| -> Vec<(String, String, bool, String)> {
        ModuleIr::build("blank", &GameFiles(&files, from_git))
            .expect("builds")
            .areas[0]
            .instances
            .iter()
            .filter(|instance| instance.kind == Kind::Door)
            .map(|instance| {
                (
                    String::from_utf8_lossy(&instance.tag).into_owned(),
                    String::from_utf8_lossy(&instance.placed_tag).into_owned(),
                    instance.locked,
                    instance.conversation.clone(),
                )
            })
            .collect()
    };
    let read_as = |tag: &str, placed: &str| {
        (
            tag.to_string(),
            placed.to_string(),
            true,
            "git_talk".to_string(),
        )
    };

    assert_eq!(
        doors(false),
        [
            read_as("VaultDoor", ""),
            read_as("Elevator", "git_tag"),
            read_as("BareDoor", ""),
        ]
    );
    assert_eq!(
        doors(true),
        [
            read_as("", ""),
            read_as("git_tag", ""),
            read_as("BareDoor", "")
        ]
    );
}

/// A trigger that names a module and a tag leads there, whatever its
/// `LinkedToFlags` say, as K1's executable takes it out. A door whose flags
/// are 0 leads nowhere, as the Taris hideout's door does. Mission to
/// Sleheyron's trigger back onto the Ebon Hawk has flags 0, and the player
/// was stranded on the landing pad. The module is made here; no installs.
#[test]
fn trigger_leads_out_whatever_its_link_flags() {
    use asset_odyssey::made::{blank_module, gff, node, resref};
    use asset_odyssey::module::ModuleIr;
    use fmt_odyssey::gff::GffValue;

    let linked = |template: &str, flags: Option<u8>| {
        let mut fields = vec![
            ("TemplateResRef", resref(template)),
            ("Tag", GffValue::String(template.as_bytes().to_vec())),
            ("LinkedToModule", resref("ebo_m12aa")),
            ("LinkedTo", GffValue::String(b"ramp".to_vec())),
        ];
        fields.extend(flags.map(|flags| ("LinkedToFlags", GffValue::Byte(flags))));
        node(fields)
    };
    let mut files = blank_module(Vec::new(), &["Room_A"]);
    files.0.insert(
        "area.git".into(),
        gff(
            b"GIT ",
            vec![
                (
                    "TriggerList",
                    GffValue::List(vec![
                        linked("trg_flags0", Some(0)),
                        linked("trg_flags2", Some(2)),
                        linked("trg_bare", None),
                    ]),
                ),
                (
                    "Door List",
                    GffValue::List(vec![
                        linked("door_flags0", Some(0)),
                        linked("door_flags1", Some(1)),
                        linked("door_bare", None),
                    ]),
                ),
            ],
        ),
    );
    let module = ModuleIr::build("blank", &files).expect("the module builds");
    let mut seen: Vec<String> = module.areas[0]
        .instances
        .iter()
        .map(|instance| {
            let to = instance
                .linked_to
                .as_ref()
                .map(|(module, tag)| format!("{module}:{}", String::from_utf8_lossy(tag)));
            format!("{} {to:?}", String::from_utf8_lossy(&instance.tag))
        })
        .collect();
    seen.sort();
    let out = r#"Some("ebo_m12aa:ramp")"#;
    assert_eq!(
        seen,
        [
            format!("door_bare {out}"),
            "door_flags0 None".to_string(),
            format!("door_flags1 {out}"),
            format!("trg_bare {out}"),
            format!("trg_flags0 {out}"),
            format!("trg_flags2 {out}"),
        ],
        "where each door and trigger leads"
    );
}

/// A model's collision tree (AABB) whose root is an inner node with both
/// child pointers -1 reads as an empty tree, and the model reads. Echoes of
/// the Republic's room models 772qgm_01a, 748kora and 750kora have such a
/// tree. kjk followed the pointers past the file's end and refused each
/// model, and with it the whole area. The model is made in the test: one
/// mesh node with the empty tree. No installs. (approved 2026-11-24)
#[test]
fn mod_empty_aabb_tree() {
    use fmt_odyssey::mdl::{FLAG_AABB, FLAG_HEADER, FLAG_MESH, Model};

    // Offsets in the model data, which starts after the 12-byte file header.
    const ROOT: usize = 256;
    const MESH: usize = ROOT + 80;
    // A KOTOR 2 mesh header is 340 bytes before its AABB tree's offset.
    const TREE_POINTER: usize = MESH + 340;
    const TREE: usize = 800;
    let mut data = vec![0u8; 1024];
    let mut put = |at: usize, bytes: &[u8]| data[at..at + bytes.len()].copy_from_slice(bytes);
    // The geometry header's first word as KOTOR 2's writer leaves it.
    put(0, &4_285_200u32.to_le_bytes());
    put(8, b"empty");
    put(40, &(ROOT as u32).to_le_bytes());
    // The name table: one offset, to "root".
    put(184, &200u32.to_le_bytes());
    put(188, &1u32.to_le_bytes());
    put(200, &210u32.to_le_bytes());
    put(210, b"root\0");
    put(ROOT, &(FLAG_HEADER | FLAG_MESH | FLAG_AABB).to_le_bytes());
    put(TREE_POINTER, &(TREE as u32).to_le_bytes());
    // The tree's root: no bounds, both children -1, face -1 (an inner node).
    put(TREE + 24, &u32::MAX.to_le_bytes());
    put(TREE + 28, &u32::MAX.to_le_bytes());
    put(TREE + 32, &(-1i32).to_le_bytes());
    let mut mdl = vec![0u8; 12];
    mdl.extend(data);

    let model = Model::parse(&mdl, &[]).expect("a model with an empty AABB tree reads");
    let tree = model
        .root
        .mesh
        .as_ref()
        .and_then(|mesh| mesh.aabb.as_ref())
        .expect("the mesh keeps its tree");
    assert_eq!(tree.face, -1);
    assert!(tree.children.is_none(), "the empty tree has no children");
}

/// A 2DA's stored cell-data size is not read, as in the games and reone:
/// a mod's table storing 0 there (High Quality Blasters' baseitems.2da) or
/// any other wrong size reads as written. No installs (approved
/// 2026-11-05).
#[test]
fn mod_2da_size_ignored() {
    use fmt_odyssey::twoda::TwoDa;

    let row = |cells: [&str; 2]| cells.map(|cell| cell.as_bytes().to_vec()).to_vec();
    let table = TwoDa {
        columns: vec![b"label".to_vec(), b"defaultmodel".to_vec()],
        row_labels: vec![b"0".to_vec(), b"1".to_vec()],
        cells: vec![
            row(["Blaster_Pistol", "w_BlstrPstl_001"]),
            row(["Bowcaster", "w_BowCstr_001"]),
        ],
        column_separator: b'\t',
        row_separator: b'\t',
    };
    let written = table.write();
    let data_len = table
        .cells
        .iter()
        .flatten()
        .map(|cell| cell.len() + 1)
        .sum::<usize>();
    let size_at = written.len() - data_len - 2;
    for stored in [0u16, 1, u16::MAX] {
        let mut bytes = written.clone();
        bytes[size_at..size_at + 2].copy_from_slice(&stored.to_le_bytes());
        let read = TwoDa::parse(&bytes).unwrap_or_else(|e| panic!("size {stored}: {e}"));
        assert_eq!(read, table, "size {stored}");
    }
    let past_end = written.len() - 1;
    assert!(
        TwoDa::parse(&written[..past_end]).is_err(),
        "a cell cut short"
    );
}

/// An area's music waits the given delay after the area is entered (the
/// game passes `world.area_music.wait_ms`, issue 291), plays its track
/// through, waits again, and plays anew. The last area's track does not
/// carry over, and a script's start plays it at once. No installs
/// (approved 2026-11-11).
#[test]
fn area_music_waits_its_delay() {
    use asset_odyssey::sound::Song;

    const TRACK: &str = "area/mus_area_ahto";
    const DELAY: f64 = 120_000.0;
    // Each moment: the time (ms), whether the track is still heard, whether a
    // script started the music, and whether the track plays then.
    let entered: &[(f64, bool, bool, bool)] = &[
        // The last area's track is still heard as this one is entered.
        (0.0, true, false, false),
        (60_000.0, false, false, false),
        (119_999.0, false, false, false),
        (120_000.0, false, false, true),
        (150_000.0, true, false, true),
        // The track ends: the next waits the delay from then.
        (210_000.0, false, false, false),
        (329_999.0, false, false, false),
        (330_000.0, false, false, true),
        (400_000.0, false, false, false),
        // A script's MusicBackgroundPlay in the wait plays it at once.
        (410_000.0, false, true, true),
    ];
    let mut song = Some(Song::Entered);
    for &(now, heard, started, plays) in entered {
        let (turn, played) = Song::turn(song.take(), TRACK, (heard, started), now, DELAY);
        assert_eq!(played, plays, "at {now} ms: {turn:?}");
        song = Some(turn);
    }
    // An area entered with a script's start already made plays at once, and
    // a new track (a script's MusicBackgroundChangeDay) replaces the old.
    let (_, played) = Song::turn(Some(Song::Entered), TRACK, (false, true), 0.0, DELAY);
    assert!(played, "a script's start on entering");
    let playing = Some(Song::Playing("area/mus_area_valsith".into()));
    let (turn, played) = Song::turn(playing, TRACK, (true, false), 0.0, DELAY);
    assert!(played, "a new track");
    assert_eq!(turn, Song::Playing(TRACK.into()));
}

/// A weapon's texture with alpha and no TXI is drawn solid
/// (`kjk_game::material::weapon_surface`, `weapons_in_hand.look.solid`; a
/// kjk choice, issue 171: High Quality Blasters' guns showed the world
/// through them). A mod's 32-bit TGA takes its facts from a loose TXI
/// alone; with none its alpha blends on anything but a weapon, and a TXI
/// naming an env map or additive blending (a saber's blade) keeps its own
/// look on a weapon too. Needs `--features rig` (the game's library); no
/// installs (proposed 2026-11-07, not yet approved).
#[test]
fn weapon_alpha_without_txi_solid() {
    #[cfg(not(feature = "rig"))]
    println!("weapon_alpha_without_txi_solid skipped: run with --features rig");
    #[cfg(feature = "rig")]
    {
        use asset_odyssey::texture::TextureIr;
        use fmt_odyssey::texture::Texture;
        use fmt_odyssey::txi::Txi;
        use kjk_game::material::{Surface, is_weapon_model, surface, weapon_surface};

        // A 2×2 uncompressed 32-bit TGA, alpha 8 bits, its texels' alpha low.
        let mut tga = vec![0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 2, 0, 32, 8];
        for _ in 0..4 {
            tga.extend_from_slice(&[40, 40, 40, 128]);
        }
        let texture = Texture::parse_tga(&tga).expect("the TGA parses");
        for (txi, model, expected) in [
            (None, "w_hvyblstr_001", Surface::Opaque),
            (None, "W_BlstrRfl_001", Surface::Opaque),
            (None, "p_bastilabb", Surface::OpaqueAlpha),
            (None, "plc_chair1", Surface::OpaqueAlpha),
            (
                Some("envmaptexture CM_Baremetal"),
                "w_hvyblstr_001",
                Surface::OpaqueEnvMasked,
            ),
            (
                Some("blending additive"),
                "w_lghtsbr_001",
                Surface::Additive,
            ),
            (Some("decal 1"), "w_hvyblstr_001", Surface::Blend),
        ] {
            let txi = txi.map(|line| Txi::parse(format!("{line}\r\n").as_bytes()));
            let facts = TextureIr::from_texture(&texture, txi.as_ref())
                .expect("the TGA decodes")
                .facts;
            let drawn = weapon_surface(
                surface((0, false), 1.0, (Some(&facts), &[&facts])),
                &[&facts],
                is_weapon_model(model),
            );
            assert_eq!(drawn, expected, "{model} with TXI {txi:?}");
        }
    }
}

/// A creature's body or head whose texture has alpha and no TXI is drawn
/// solid in an area with no env map (`kjk_game::material::worn_surface`,
/// `creatures.look.solid`; a kjk choice: under TAA the world showed
/// through Bastila's shoulders in the Taris Sith base, which names no env
/// map). Any other model keeps blending by its alpha, and so do a mesh with
/// a transparency hint, a texture whose TXI names an env map or a decal,
/// and a texture whose alpha is zero everywhere (so invisible creature
/// models such as floating lightsabers stay invisible). Needs `--features
/// rig` (the game's library); no installs (proposed 2026-11-13, not yet
/// approved).
#[test]
fn creature_alpha_without_envmap_solid() {
    #[cfg(not(feature = "rig"))]
    println!("creature_alpha_without_envmap_solid skipped: run with --features rig");
    #[cfg(feature = "rig")]
    {
        use asset_odyssey::texture::TextureIr;
        use fmt_odyssey::dxt;
        use fmt_odyssey::texture::Texture;
        use fmt_odyssey::txi::Txi;
        use kjk_game::material::{Surface, surface, worn_surface};

        // A 2×2 uncompressed 32-bit TGA, alpha 8 bits, its texels' alpha low.
        let mut tga = vec![0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 2, 0, 32, 8];
        for _ in 0..4 {
            tga.extend_from_slice(&[40, 40, 40, 128]);
        }
        let texture = Texture::parse_tga(&tga).expect("the TGA parses");
        // (TXI line, worn by a creature, transparency hint, surface drawn)
        for (txi, worn, hint, expected) in [
            (None, true, 0, Surface::Opaque),
            (None, false, 0, Surface::OpaqueAlpha),
            (None, true, 2, Surface::OpaqueAlpha),
            (
                Some("envmaptexture CM_Baremetal"),
                true,
                0,
                Surface::OpaqueEnvMasked,
            ),
            (Some("decal 1"), true, 0, Surface::Blend),
        ] {
            let txi = txi.map(|line| Txi::parse(format!("{line}\r\n").as_bytes()));
            let facts = TextureIr::from_texture(&texture, txi.as_ref())
                .expect("the TGA decodes")
                .facts;
            assert!(!facts.all_transparent);
            let drawn = worn_surface(
                surface((hint, true), 1.0, (Some(&facts), &[&facts])),
                &[&facts],
                worn,
                hint,
            );
            assert_eq!(drawn, expected, "worn {worn}, hint {hint}, TXI {txi:?}");
        }

        // An all-zero-alpha 32-bit TGA stays OpaqueAlpha (invisible) even when
        // worn with hint 0 and no TXI.
        let mut invisible = vec![0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 2, 0, 32, 8];
        for _ in 0..4 {
            invisible.extend_from_slice(&[40, 200, 40, 0]);
        }
        let invisible_tex = Texture::parse_tga(&invisible).expect("the invisible TGA parses");
        let invisible_facts = TextureIr::from_texture(&invisible_tex, None)
            .expect("the invisible TGA decodes")
            .facts;
        assert!(invisible_facts.all_transparent);
        assert_eq!(
            worn_surface(
                surface(
                    (0, true),
                    1.0,
                    (Some(&invisible_facts), &[&invisible_facts])
                ),
                &[&invisible_facts],
                true,
                0,
            ),
            Surface::OpaqueAlpha
        );

        // DXT5 all-transparent vs non-zero alpha detection.
        let zero_dxt5 = [0u8; 16];
        assert!(dxt::dxt5_all_transparent(&zero_dxt5));
        let mut nonzero_dxt5 = [0u8; 16];
        nonzero_dxt5[0] = 128;
        assert!(!dxt::dxt5_all_transparent(&nonzero_dxt5));
    }
}

/// A punch-through texture (TXI `blending punchthrough`) is cut out, not
/// blended (`kjk_game::material::Surface::Cutout`): each texel is solid or,
/// at alpha 0, gone, as KOTOR's executable draws it with no blending and its
/// alpha test `GL_GREATER 0`. The Kashyyyk Wookiees' fur is one, and
/// blended, its faint edges hid parts of their bodies. A skinned mesh is cut
/// out too, and a TXI that also names an env map keeps the env map's mask.
/// Needs `--features rig` (the game's library); no installs (proposed
/// and approved 2026-11-12).
#[test]
fn punch_through_cut_out() {
    #[cfg(not(feature = "rig"))]
    println!("punch_through_cut_out skipped: run with --features rig");
    #[cfg(feature = "rig")]
    {
        use asset_odyssey::texture::TextureIr;
        use fmt_odyssey::texture::Texture;
        use fmt_odyssey::txi::Txi;
        use kjk_game::material::{Surface, surface};

        // A 2×2 uncompressed 32-bit TGA, alpha 8 bits, its texels' alpha low.
        let mut tga = vec![0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 2, 0, 32, 8];
        for _ in 0..4 {
            tga.extend_from_slice(&[40, 40, 40, 128]);
        }
        let texture = Texture::parse_tga(&tga).expect("the TGA parses");
        for (txi, skinned, expected) in [
            ("blending punchthrough", true, Surface::Cutout),
            ("blending punchthrough", false, Surface::Cutout),
            (
                "blending punchthrough\r\nenvmaptexture CM_Baremetal",
                true,
                Surface::OpaqueEnvMasked,
            ),
            ("blending additive", false, Surface::Additive),
        ] {
            let txi = Txi::parse(format!("{txi}\r\n").as_bytes());
            let facts = TextureIr::from_texture(&texture, Some(&txi))
                .expect("the TGA decodes")
                .facts;
            let drawn = surface((0, skinned), 1.0, (Some(&facts), &[&facts]));
            assert_eq!(drawn, expected, "TXI {txi:?}, skinned {skinned}");
        }
    }
}

/// A room's mesh whose diffuse is `NULL` and that has no lightmap is drawn
/// untextured (`kjk_game::material::mesh_drawn`), as KOTOR 2's executable
/// draws it. The Ebon Hawk's rooms lie over such a plane. Without it, the
/// hyperspace sky showed blue through the seams of the floor (issue 441).
/// Such a mesh that casts shadows is not drawn: the Dantooine enclave's
/// rooms each have one, a box whose lid hid the sky above the council
/// chamber's round opening. Such a mesh on a creature, a placeable or a door is still not drawn. A
/// mesh that names a texture of which none loaded is not drawn either. An
/// untextured mesh whose alpha is below 1 is blended, not drawn solid.
/// Needs `--features rig` (the game's library); no installs (proposed
/// 2026-11-16, not yet approved).
#[test]
fn untextured_mesh_drawn() {
    #[cfg(not(feature = "rig"))]
    println!("untextured_mesh_drawn skipped: run with --features rig");
    #[cfg(feature = "rig")]
    {
        use kjk_game::material::{Surface, mesh_drawn, surface};

        // ((room, casts shadows), (diffuse named, loaded), (lightmap named,
        // loaded), drawn)
        for (room, texture, lightmap, drawn) in [
            ((true, false), (false, false), (false, false), true),
            ((true, true), (false, false), (false, false), false),
            ((false, false), (false, false), (false, false), false),
            ((true, false), (true, false), (false, false), false),
            ((true, false), (true, false), (true, false), false),
            ((true, false), (true, false), (true, true), true),
            ((true, true), (true, true), (false, false), true),
            ((false, false), (false, false), (true, true), true),
            ((false, false), (true, true), (false, false), true),
        ] {
            assert_eq!(
                mesh_drawn(room, texture, lightmap),
                drawn,
                "room and shadow {room:?}, diffuse {texture:?}, lightmap {lightmap:?}"
            );
        }
        for (alpha, expected) in [
            (1.0, Surface::Opaque),
            (0.0, Surface::Blend),
            (0.25, Surface::Blend),
        ] {
            assert_eq!(
                surface((0, false), alpha, (None, &[])),
                expected,
                "alpha {alpha}"
            );
        }
    }
}

/// Every TGA layout a mod's texture may come in reads, with its rows bottom
/// to top as a TPC's (`fmt_odyssey::texture::Texture::parse_tga_layers`):
/// true colour at 32, 24 and 16 bits, raw or run-length encoded, grey with
/// and without alpha, colour-mapped, an unused colour map skipped; a TXI's
/// `cube` stacks six faces in it, and a TXI flip-book's sheet is cut into
/// its frames (`parse_tga_frames`). A texture that did not read was drawn
/// white (issue 276). The descriptor's corner bits change nothing, because
/// TSL's executable never reads them: a file said to start at the top left,
/// or to run right to left, reads its texels in stored order, bottom row
/// first (issue 559). No installs (proposed 2026-11-10, the flip-book sheet
/// 2026-11-12; approved 2026-11-12; its frames' order in the stored bands
/// changed and approved the same day; the corner bits ignored proposed
/// 2026-11-17, not yet approved).
#[test]
fn tga_layouts_read() {
    use fmt_odyssey::texture::Texture;

    // How a layout reads the image's colours (grey, or without alpha).
    type Reads = fn([u8; 4]) -> [u8; 4];
    // A 2×2 image, top row red and green, bottom row blue and clear white,
    // as RGBA top to bottom.
    const IMAGE: [[u8; 4]; 4] = [
        [255, 0, 0, 255],
        [0, 255, 0, 255],
        [0, 0, 255, 255],
        [255, 255, 255, 0],
    ];
    let header = |kind: u8, depth: u8, descriptor: u8, map: &[u8], map_depth: u8| {
        let entries = (map.len() / usize::from(map_depth).div_ceil(8).max(1)) as u8;
        let mut tga = vec![
            0,
            u8::from(!map.is_empty()),
            kind,
            0,
            0,
            entries,
            0,
            map_depth,
        ];
        tga.extend_from_slice(&[0, 0, 0, 0, 2, 0, 2, 0, depth, descriptor]);
        tga.extend_from_slice(map);
        tga
    };
    // The image's texels in a file's order: bottom row first, each row left
    // to right, whatever corner the descriptor names. TSL's executable never
    // reads the descriptor's corner bits, so a file draws its stored texels
    // that way in the game (issue 559).
    let texels = || -> Vec<[u8; 4]> {
        [1, 0]
            .iter()
            .flat_map(|row| IMAGE[row * 2..row * 2 + 2].to_vec())
            .collect()
    };
    let bgra = |[r, g, b, a]: [u8; 4]| vec![b, g, r, a];
    let bgr = |[r, g, b, _]: [u8; 4]| vec![b, g, r];
    let argb1555 = |[r, g, b, a]: [u8; 4]| {
        let bits = (u16::from(a > 127) << 15)
            | (u16::from(r >> 3) << 10)
            | (u16::from(g >> 3) << 5)
            | u16::from(b >> 3);
        bits.to_le_bytes().to_vec()
    };
    let opaque = |rgba: [u8; 4]| [rgba[0], rgba[1], rgba[2], 255];
    let grey = |[r, ..]: [u8; 4]| [r, r, r, 255];
    let file = |kind: u8, depth: u8, descriptor: u8, texel: &dyn Fn([u8; 4]) -> Vec<u8>| {
        let mut tga = header(kind, depth, descriptor, &[], 0);
        tga.extend(texels().into_iter().flat_map(texel));
        tga
    };
    // Run-length encoded: one raw packet of all four texels.
    let rle = |depth: u8, texel: &dyn Fn([u8; 4]) -> Vec<u8>| {
        let mut tga = header(10, depth, 8, &[], 0);
        tga.push(3);
        tga.extend(texels().into_iter().flat_map(texel));
        tga
    };
    // Colour-mapped: a palette of the four colours, indexed in order.
    let indexed = |kind: u8| {
        let palette: Vec<u8> = IMAGE.into_iter().flat_map(bgra).collect();
        let mut tga = header(kind, 8, 8, &palette, 32);
        let index = |texel: [u8; 4]| IMAGE.iter().position(|c| *c == texel).unwrap() as u8;
        tga.extend(texels().into_iter().map(index));
        tga
    };
    let mut unused_map = header(2, 24, 0, &[1, 2, 3, 4, 5, 6], 24);
    unused_map.extend(texels().into_iter().flat_map(bgr));
    let cases: [(&str, Vec<u8>, Reads); 11] = [
        ("32-bit", file(2, 32, 8, &bgra), |c| c),
        ("32-bit, top-down bit", file(2, 32, 0x28, &bgra), |c| c),
        ("32-bit, right-left bit", file(2, 32, 0x18, &bgra), |c| c),
        ("24-bit", file(2, 24, 0, &bgr), opaque),
        ("24-bit, run-length", rle(24, &bgr), opaque),
        ("32-bit, run-length", rle(32, &bgra), |c| c),
        ("16-bit with alpha", file(2, 16, 1, &argb1555), |c| c),
        ("8-bit grey", file(3, 8, 0, &|[r, ..]| vec![r]), grey),
        (
            "grey with alpha",
            file(3, 16, 8, &|[r, _, _, a]| vec![r, a]),
            |c| [c[0], c[0], c[0], c[3]],
        ),
        ("colour-mapped", indexed(1), |c| c),
        ("an unused colour map", unused_map, opaque),
    ];
    for (layout, tga, expected) in cases {
        let texture = Texture::parse_tga(&tga).unwrap_or_else(|error| panic!("{layout}: {error}"));
        let read: Vec<[u8; 4]> =
            (texture.rgba(0, 0).expect("it decodes").as_chunks::<4>().0).to_vec();
        assert_eq!(read, IMAGE.map(expected), "{layout}");
    }
    // A cube map: six 2×2 faces in one 2×12 image, kept in stored order.
    let mut cube = header(2, 24, 0, &[], 0);
    cube[14] = 12;
    cube.extend((0..24u8).flat_map(|texel| [texel, texel, texel]));
    let texture = Texture::parse_tga_layers(&cube, 6).expect("the cube parses");
    assert!(texture.cube && texture.layers.len() == 6);
    let faces: Vec<u8> = (0..6).map(|face| texture.layers[face][0].data[0]).collect();
    assert_eq!(faces, [0, 4, 8, 12, 16, 20]);
    // A flip-book sheet: a 4×2 image of 2×2 frames, each 2×1, each texel
    // its stored place. The frames come out in the order the file stores
    // them, as TSL's executable cuts them, left to right from the band
    // stored first, each its own layer (a mod's glowing blade edge drew its
    // whole sheet across the blade; a console's frames played out of
    // order). So it is whether the file stores its bottom row first or its
    // top row first.
    for descriptor in [0, 0x20] {
        let mut sheet = header(2, 24, descriptor, &[], 0);
        sheet[12] = 4;
        sheet.extend((0..8u8).flat_map(|texel| [texel, texel, texel]));
        let texture = Texture::parse_tga_frames(&sheet, 2, 2).expect("the sheet parses");
        let frames: Vec<Vec<u8>> = (texture.layers.iter())
            .map(|frame| frame[0].data.iter().step_by(3).copied().collect())
            .collect();
        assert_eq!(frames, [[0, 1], [2, 3], [4, 5], [6, 7]]);
        assert!(Texture::parse_tga_frames(&sheet, 3, 2).is_err());
    }
}

/// Flip-book textures (`proceduretype cycle`). A TXI may start with a UTF-8
/// byte order mark, hold comment lines and leave out `fps`, which then
/// plays one frame a second. A flip-book TPC whose own TXI names its frames
/// is read in the games' own layout, each frame stored after the other.
/// Every flip-book TPC both games ship is laid out that way (all are DXT,
/// each counts one mip level in its header), and a sheet's bytes can come
/// out the same, so such a TPC is read that way even when it might be a
/// sheet. A TPC that shows it holds one sheet of its frames is cut into a
/// grid, left to right from the band stored first, as a TGA's sheet is. A
/// TPC shows it with a loose TXI that names frames its own TXI lacks
/// (uncompressed or DXT), or as a DXT TPC that stores the sheet's own mip
/// chain. The resolver reads the loose TXI from the TPC's own layer or a
/// layer above it, never from one below, whose TXI was shipped for the
/// texture the TPC replaces. The texture keeps the TXI stored in it.
/// No installs (the games' flip-books were surveyed on 2026-11-29).
#[test]
fn tpc_flipbook_sheets_and_txi_cycle() {
    use asset_odyssey::texture::{TextureFacts, TextureIr};
    use fmt_odyssey::ResType;
    use fmt_odyssey::texture::{PixelFormat, Texture};
    use fmt_odyssey::txi::Txi;
    use vfs::resolver::Rank;

    let txi = Txi::parse(b"\xef\xbb\xbf# comment\n// slash\nproceduretype cycle\nnumx 2\nnumy 2\n");
    assert_eq!(txi.cycle(), Some((2, 2, 1.0)));
    assert_eq!(txi.cycle_frames(), Some((2, 2)));
    assert_eq!(TextureFacts::from_txi(&txi, false).cycle, Some((4, 1.0)));

    const CYCLE: &str = "proceduretype cycle\nnumx 2\nnumy 2\nfps 8\n";
    // A TPC of `side` × `side` texels: its header (`encoding` 4 is RGBA
    // uncompressed, DXT5 compressed), its stored `levels`, then `txi`.
    let tpc = |side: u16, compressed: bool, levels: &[Vec<u8>], txi: &str| {
        let mut tpc = vec![0u8; 128];
        if compressed {
            tpc[0..4].copy_from_slice(&(levels[0].len() as u32).to_le_bytes());
        }
        tpc[8..10].copy_from_slice(&side.to_le_bytes());
        tpc[10..12].copy_from_slice(&side.to_le_bytes());
        tpc[12] = 4;
        tpc[13] = levels.len() as u8;
        tpc.extend(levels.concat());
        tpc.extend(txi.as_bytes());
        tpc
    };
    // Texel or block `n` of a level holds the value `n` in its first byte.
    let rgba = |count: u8| (0..count).flat_map(|n| [n, n, n, 255]).collect::<Vec<u8>>();
    let blocks = |count: u8| (0..count).flat_map(|n| [n; 16]).collect::<Vec<u8>>();
    // Each frame's first level, by the first byte of each texel or block.
    let frames = |texture: &Texture| -> Vec<Vec<u8>> {
        let step = if texture.format == PixelFormat::Rgba8 {
            4
        } else {
            16
        };
        (texture.layers.iter())
            .map(|chain| chain[0].data.iter().step_by(step).copied().collect())
            .collect()
    };
    // A 4×4 image of 2×2 frames, or a 16×16 DXT image of 8×8 frames (two
    // by two blocks): stored one after the other, or cut from one sheet.
    let in_order = vec![
        vec![0, 1, 2, 3],
        vec![4, 5, 6, 7],
        vec![8, 9, 10, 11],
        vec![12, 13, 14, 15],
    ];
    let grid = vec![
        vec![0, 1, 4, 5],
        vec![2, 3, 6, 7],
        vec![8, 9, 12, 13],
        vec![10, 11, 14, 15],
    ];
    let dxt_mips = [blocks(16), blocks(4)];
    let cases = [
        (
            "its own TXI",
            4,
            false,
            vec![rgba(16)],
            CYCLE,
            None,
            &in_order,
        ),
        (
            "a loose TXI",
            4,
            false,
            vec![rgba(16)],
            "",
            Some(CYCLE),
            &grid,
        ),
        (
            "its own TXI over a loose one",
            4,
            false,
            vec![rgba(16)],
            CYCLE,
            Some("proceduretype cycle\nnumx 4\nnumy 1\n"),
            &in_order,
        ),
        (
            "DXT of one level",
            16,
            true,
            vec![blocks(16)],
            CYCLE,
            None,
            &in_order,
        ),
        (
            "DXT with the sheet's mips",
            16,
            true,
            dxt_mips.to_vec(),
            CYCLE,
            None,
            &grid,
        ),
        (
            "DXT with a loose TXI",
            16,
            true,
            vec![blocks(16)],
            "",
            Some(CYCLE),
            &grid,
        ),
    ];
    for (what, side, compressed, levels, own, loose, expected) in cases {
        let bytes = tpc(side, compressed, &levels, own);
        let texture = Texture::parse_tpc_with_txi(&bytes, loose.map(str::as_bytes))
            .unwrap_or_else(|error| panic!("{what}: {error}"));
        assert_eq!(&frames(&texture), expected, "{what}");
        assert_eq!(
            texture.txi,
            Txi::parse(own.as_bytes()),
            "{what}: the TXI stored in it"
        );
    }
    let embedded = Texture::parse_tpc(&tpc(4, false, &[rgba(16)], CYCLE)).expect("it parses");
    let ir = TextureIr::from_texture(&embedded, None).expect("it decodes");
    assert_eq!(ir.frame_mips.len(), 4);
    assert_eq!(ir.facts.cycle, Some((4, 8.0)));

    // The TPC in a layer of `rank`, its loose TXI in its own layer, in one
    // above it, or in one below it.
    let resources = |entries: &[(&str, ResType, &Vec<u8>)]| -> SyntheticResources {
        (entries.iter())
            .map(|&(name, restype, bytes)| ((name.to_string(), restype), bytes.clone()))
            .collect()
    };
    let txi_bytes = CYCLE.as_bytes().to_vec();
    let flat = tpc(4, false, &[rgba(16)], "");
    let tpc_entry = ("fx", ResType::TPC, &flat);
    let txi_entry = ("fx", ResType::TXI, &txi_bytes);
    let layouts = [
        (
            "in the TPC's layer",
            vec![(Rank::Directory, resources(&[tpc_entry, txi_entry]))],
            4,
        ),
        (
            "above the TPC",
            vec![
                (Rank::Key, resources(&[tpc_entry])),
                (Rank::Directory, resources(&[txi_entry])),
            ],
            4,
        ),
        (
            "below the TPC",
            vec![
                (Rank::Key, resources(&[txi_entry])),
                (Rank::Directory, resources(&[tpc_entry])),
            ],
            1,
        ),
    ];
    for (what, layers, expected) in layouts {
        let resolver = synthetic_layered_resolver(vfs::Game::Kotor2, layers, Default::default());
        let texture = resolver.texture("fx").expect("the TPC reads");
        assert_eq!(texture.layers.len(), expected, "a loose TXI {what}");
    }
}

/// A TGA's mip levels are made when it is loaded
/// (`asset_odyssey::texture::TextureIr::from_texture`). A TGA stores its
/// first level alone, and a mod's textures, almost all TGAs, shimmered at a
/// distance with none below it (a Discord report of an HD texture pack's
/// Taris skyline, and issue 407's grate). The chain runs down to one texel,
/// each level half the one above it, whatever the image's size. Its first
/// level is the image as it was. Each texel below it averages the stored
/// values of the four it covers, alpha too, as the games' own TPCs were
/// made (their stored second levels match that, not an average of light or
/// one whose colours count by alpha), so one opaque red texel and three
/// clear black ones make a dark red texel a quarter opaque, with or without
/// an env map. A TXI with `mipmap 0` (which the
/// games give their screens' art) keeps the one level, and a TPC's stored
/// levels stay as they are, one or many. No installs (proposed 2026-11-15,
/// not yet approved).
#[test]
fn tga_mips_made() {
    use asset_odyssey::texture::TextureIr;
    use fmt_odyssey::texture::Texture;
    use fmt_odyssey::txi::Txi;

    // A 32-bit TGA of `width` × `height`, its texels BGRA bottom to top.
    let tga = |width: u8, height: u8, texels: &[[u8; 4]]| {
        let mut tga = vec![
            0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, width, 0, height, 0, 32, 8,
        ];
        tga.extend(texels.iter().flat_map(|[r, g, b, a]| [*b, *g, *r, *a]));
        tga
    };
    let loaded = |bytes: &[u8], txi: Option<&str>| {
        let texture = Texture::parse_tga(bytes).expect("the TGA parses");
        let txi = txi.map(|text| Txi::parse(text.as_bytes()));
        let ir = TextureIr::from_texture(&texture, txi.as_ref()).expect("it decodes");
        (texture, ir)
    };
    let grey = |count: usize| -> Vec<[u8; 4]> {
        (0..count).map(|texel| [texel as u8, 128, 7, 255]).collect()
    };
    for (width, height, sizes) in [
        (8u8, 8u8, vec![(8, 8), (4, 4), (2, 2), (1, 1)]),
        (6, 3, vec![(6, 3), (3, 1), (1, 1)]),
    ] {
        let (texture, ir) = loaded(
            &tga(
                width,
                height,
                &grey(usize::from(width) * usize::from(height)),
            ),
            None,
        );
        let lengths: Vec<usize> = ir.mips.iter().map(Vec::len).collect();
        let expected: Vec<usize> = sizes.iter().map(|(w, h)| w * h * 4).collect();
        assert_eq!(lengths, expected, "{width}x{height}");
        assert_eq!(ir.mips[0], texture.stored_rgba(0, 0).expect("it decodes"));
    }

    let edge = tga(
        2,
        2,
        &[[255, 0, 0, 255], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0]],
    );
    let (_, ir) = loaded(&edge, None);
    assert_eq!(ir.mips[1], [64, 0, 0, 64], "dark red, a quarter opaque");
    // Four texels of one colour average to that colour, every value of it.
    for value in 0..=255u8 {
        let (_, ir) = loaded(&tga(2, 2, &[[value, 0, 255, 255]; 4]), None);
        assert_eq!(ir.mips[1], [value, 0, 255, 255], "value {value}");
    }
    let (_, ir) = loaded(
        &edge,
        Some(
            "envmaptexture cm_baremetal
",
        ),
    );
    assert_eq!(
        ir.mips[1],
        [64, 0, 0, 64],
        "an env map's mask averages alike"
    );

    let (_, ir) = loaded(
        &tga(8, 8, &grey(64)),
        Some(
            "mipmap 0
",
        ),
    );
    assert_eq!(ir.mips.len(), 1, "mipmap 0 keeps one level");

    // An uncompressed RGBA TPC of 4×4: its header, then its stored levels.
    let tpc = |levels: &[Vec<u8>]| {
        let mut tpc = vec![0u8; 128];
        tpc[8] = 4;
        tpc[10] = 4;
        tpc[12] = 4;
        tpc[13] = levels.len() as u8;
        tpc.extend(levels.concat());
        tpc
    };
    let level = |side: usize, value: u8| [value, 9, 200, 255].repeat(side * side);
    for levels in [
        vec![level(4, 10)],
        vec![level(4, 10), level(2, 99), level(1, 3)],
    ] {
        let texture = Texture::parse_tpc(&tpc(&levels)).expect("the TPC parses");
        let ir = TextureIr::from_texture(&texture, None).expect("it decodes");
        assert_eq!(ir.mips, levels, "a TPC's {} stored levels", levels.len());
    }
}

/// A texture's TXI is picked as KOTOR 2's executable picks it
/// (`CAuroraInterface::GetResource`, `fmt_odyssey::texture::texture_txi`).
/// A loose TXI of the texture's name comes first, even an empty one.
/// Without one, a TPC's own stored TXI is used. A TGA has none of its own,
/// so it takes the TXI of the TPC of its name beneath it. High Quality
/// Blasters ships its gun TGAs without TXIs over the game's TPCs, whose TXI
/// names an env map; kjk read none and drew the guns see-through (issue
/// 171). A TGA with no TPC beneath it and no loose TXI has none. A TGA that
/// keeps its stock TPC's env map is env-masked, so its mip levels count
/// every texel alike. No installs (proposed 2026-11-15, not yet approved).
#[test]
fn texture_txi_order() {
    use asset_odyssey::texture::TextureIr;
    use fmt_odyssey::ResType;
    use fmt_odyssey::texture::{Texture, texture_txi};
    use fmt_odyssey::txi::Txi;

    // A 2×2 uncompressed RGBA TPC with `txi` stored after its pixels.
    let tpc = |txi: &str| {
        let mut tpc = vec![0u8; 128];
        tpc[8] = 2;
        tpc[10] = 2;
        tpc[12] = 4;
        tpc[13] = 1;
        tpc.extend([200u8, 200, 200, 255].repeat(4));
        tpc.extend(txi.as_bytes());
        tpc
    };
    // A 2×2 32-bit TGA: one opaque red texel, three clear black ones.
    let mut tga = vec![0u8, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 2, 0, 32, 8];
    for texel in [[0, 0, 255, 255], [0, 0, 0, 0], [0, 0, 0, 0], [0, 0, 0, 0]] {
        tga.extend(texel);
    }
    let stock = tpc("envmaptexture CM_Baremetal
");
    let own = Texture::parse_tpc(&tpc("blending additive
"))
    .expect("the TPC parses");
    let mod_tga = Texture::parse_tga(&tga).expect("the TGA parses");
    let parsed = |text: &str| Some(Txi::parse(text.as_bytes()));
    // What the resolver holds for the name: a loose TXI, a TPC.
    let holding = |txi: Option<&'static str>, tpc: Option<&Vec<u8>>| {
        let tpc = tpc.cloned();
        move |restype: ResType| match restype {
            ResType::TXI => txi.map(|text| text.as_bytes().to_vec()),
            ResType::TPC => tpc.clone(),
            _ => None,
        }
    };
    for (what, texture, read, expected) in [
        (
            "a loose TXI over a TPC's own",
            &own,
            holding(
                Some(
                    "decal 1
",
                ),
                Some(&stock),
            ),
            parsed("decal 1"),
        ),
        (
            "an empty loose TXI over a TPC's own",
            &own,
            holding(Some(""), Some(&stock)),
            parsed(""),
        ),
        (
            "a TPC's own",
            &own,
            holding(None, Some(&stock)),
            parsed("blending additive"),
        ),
        (
            "a TGA over a stock TPC",
            &mod_tga,
            holding(None, Some(&stock)),
            parsed("envmaptexture CM_Baremetal"),
        ),
        (
            "a loose TXI over a TGA's stock TPC",
            &mod_tga,
            holding(
                Some(
                    "decal 1
",
                ),
                Some(&stock),
            ),
            parsed("decal 1"),
        ),
        (
            "a TGA with no TPC beneath",
            &mod_tga,
            holding(None, None),
            None,
        ),
    ] {
        assert_eq!(texture_txi(Some(texture), read), expected, "{what}");
    }

    let inherited = texture_txi(Some(&mod_tga), holding(None, Some(&stock)));
    let ir = TextureIr::from_texture(&mod_tga, inherited.as_ref()).expect("it decodes");
    assert_eq!(ir.facts.envmap.as_deref(), Some("cm_baremetal"));
    // Every texel counted alike, by its stored value: a quarter of full red
    // is 64, and so is a quarter of full alpha.
    assert_eq!(ir.mips[1], [64, 0, 0, 64]);
}

/// A texture larger than the GPU takes is reduced to fit
/// (`asset_odyssey::texture::TextureIr::within`), as the scene and the
/// screens upload it. The Swoop Monitor Replacement Pack's 22528-texel-wide
/// sheet in the Nar Shaddaa docks ended the game on a GPU that takes 16384
/// a side. Its largest levels are dropped while a smaller one follows. One
/// level left too large is decoded and halved, each texel the average of
/// the two by two it covers, as are each frame of a flip-book and each
/// face of a cube. A texture that fits is kept as it is. No installs
/// (proposed and approved 2026-11-12).
#[test]
fn oversized_textures_fit() {
    use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};

    let texture = |width: u32, height: u32, encoding: Encoding, mips: Vec<Vec<u8>>| TextureIr {
        width,
        height,
        encoding,
        mips,
        cube: false,
        frames: 1,
        facts: TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    // An 8×2 RGBA8 image of one level: four 2×2 squares, each texel of a
    // square one of its four values.
    let texel = |x: u8, y: u8| [x * 10 + y, 0, 0, 255];
    let wide: Vec<u8> = (0..2)
        .flat_map(|y| (0..8).flat_map(move |x| texel(x, y)))
        .collect();
    let one_level = texture(8, 2, Encoding::Rgba8, vec![wide.clone()]);
    assert!(one_level.within(8).is_none(), "it fits as it is");
    let fitted = one_level.within(4).expect("it is reduced");
    assert_eq!((fitted.width, fitted.height), (4, 1));
    let reds: Vec<u8> = fitted.mips[0].iter().step_by(4).copied().collect();
    assert_eq!(
        reds,
        [5, 25, 45, 65],
        "each texel the average of its square"
    );

    // DXT1 of 8×8 with its chain (8×8, 4×4, 2×2, 1×1): the top level goes.
    let blocks =
        |width: u32, height: u32| vec![0u8; (width.div_ceil(4) * height.div_ceil(4) * 8) as usize];
    let chain: Vec<Vec<u8>> = [8, 4, 2, 1].map(|side| blocks(side, side)).to_vec();
    let fitted = (texture(8, 8, Encoding::Bc1, chain.clone()))
        .within(4)
        .expect("it is reduced");
    assert_eq!(
        (fitted.width, fitted.height, fitted.encoding),
        (4, 4, Encoding::Bc1)
    );
    assert_eq!(fitted.mips, chain[1..]);
    // One level of DXT1 too large: decoded to RGBA8, then halved.
    let fitted = (texture(8, 8, Encoding::Bc1, vec![blocks(8, 8)]))
        .within(4)
        .expect("it is reduced");
    assert_eq!(
        (fitted.width, fitted.height, fitted.encoding),
        (4, 4, Encoding::Rgba8)
    );
    assert_eq!(fitted.mips[0].len(), 4 * 4 * 4);

    // A flip-book of two frames, each reduced as its first is; a cube's
    // six faces the same.
    let mut book = texture(8, 2, Encoding::Rgba8, vec![wide.clone()]);
    book.frame_mips = vec![wide.clone(), wide.clone()]
        .into_iter()
        .map(|frame| vec![frame])
        .collect();
    book.frames = 2;
    let mut cube = texture(8, 2, Encoding::Rgba8, vec![wide.clone()]);
    cube.faces = vec![vec![wide.clone()]; 6];
    for reduced in [book.within(4), cube.within(4)] {
        let reduced = reduced.expect("it is reduced");
        let layers = reduced.frame_mips.iter().chain(&reduced.faces);
        for layer in layers {
            assert_eq!(layer, &reduced.mips, "every layer reduced alike");
        }
    }
}

/// A `baseitems.2da` row is a weapon by its columns, as the executables
/// read it (`sim::combat::Delivery::of_columns`). Read so, every weapon row
/// K1 and TSL share delivers as its number says (`of_base_item`), and a row
/// the number table lacks still fights: TSL's force pike, and the mining
/// lasers K2CP moves to rows of their own, which kjk drew as fists. The
/// columns are the games' own cells. No installs (proposed and approved
/// 2026-11-12).
#[test]
fn weapon_rows_by_columns() {
    use sim::combat::Delivery;
    use sim::combat::sheet::{Blaster, SaberShape, WeaponColumns};
    // Each row: weaponwield, weapontype, damageflags, weaponsize,
    // rangedweapon, ammunitiontype (0 for an empty cell).
    let columns = |[wield, kind, damage, size, ranged, ammunition]: [i64; 6]| {
        let cell = |value: i64| (value != 0).then_some(value);
        WeaponColumns {
            wield: cell(wield),
            kind: cell(kind),
            damage: cell(damage),
            size: cell(size),
            ranged: ranged != 0,
            ammunition: cell(ammunition),
        }
    };
    let shared: [(u16, [i64; 6]); 30] = [
        (0, [3, 1, 1, 4, 0, 0]),
        (1, [1, 1, 1, 1, 0, 0]),
        (2, [2, 1, 4, 3, 0, 0]),
        (3, [2, 1, 4, 3, 0, 0]),
        (4, [2, 1, 2, 2, 0, 0]),
        (5, [2, 1, 2, 2, 0, 0]),
        (6, [3, 1, 4, 4, 0, 0]),
        (7, [3, 1, 4, 4, 0, 0]),
        (8, [2, 1, 4096, 3, 0, 0]),
        (9, [3, 1, 4096, 4, 0, 0]),
        (10, [2, 1, 4096, 2, 0, 0]),
        (11, [0, 0, 0, 0, 0, 0]),
        (12, [4, 4, 4096, 2, 1, 1]),
        (13, [4, 4, 4096, 2, 1, 1]),
        (14, [4, 4, 4096, 2, 1, 1]),
        (15, [4, 4, 2048, 2, 1, 2]),
        (16, [4, 4, 16, 2, 1, 3]),
        (17, [4, 4, 1024, 2, 1, 4]),
        (18, [5, 4, 2048, 4, 1, 2]),
        (19, [5, 4, 4096, 4, 1, 5]),
        (20, [5, 4, 4096, 4, 1, 1]),
        (21, [5, 4, 16, 4, 1, 3]),
        (22, [5, 4, 1024, 4, 1, 4]),
        (23, [6, 4, 4096, 4, 1, 1]),
        (24, [6, 4, 4096, 4, 1, 3]),
        (77, [5, 4, 4096, 4, 1, 1]),
        (78, [3, 1, 2, 4, 0, 0]),
        (79, [3, 1, 4, 4, 0, 0]),
        (80, [2, 1, 4, 3, 0, 0]),
        (81, [0, 3, 4, 0, 0, 0]),
    ];
    for (row, cells) in shared {
        assert_eq!(
            Delivery::of_columns(&columns(cells)),
            Delivery::of_base_item(row),
            "baseitems.2da row {row}"
        );
    }
    // TSL's force pike (row 93) and K2CP's mining laser and advanced mining
    // laser (rows it appends, 104 and 105 on an unmodded TSL).
    let unshared: [(u16, [i64; 6], Delivery); 3] = [
        (93, [3, 1, 1, 4, 0, 0], Delivery::Melee),
        (
            104,
            [4, 4, 4096, 2, 1, 1],
            Delivery::Blaster(Blaster::Pistol),
        ),
        (
            105,
            [5, 4, 4096, 4, 1, 1],
            Delivery::Blaster(Blaster::Rifle),
        ),
    ];
    for (row, cells, delivery) in unshared {
        assert_eq!(Delivery::of_base_item(row), None);
        assert_eq!(Delivery::of_row(row, &columns(cells)), Some(delivery));
    }
    // A row's number wins where the games share it.
    let staff = columns([3, 1, 4096, 4, 0, 0]);
    assert_eq!(
        Delivery::of_row(8, &staff),
        Some(Delivery::Saber(SaberShape::Single))
    );
}

/// A texture saved with an alpha channel it leaves opaque throughout has no
/// alpha to draw by (`fmt_odyssey::texture::Texture::has_alpha`), so its
/// mesh is drawn opaque, first and whatever its order among see-through
/// meshes, as its blend comes to the same: a modded head's 32-bit face drawn
/// as a blended surface came after its eyelashes from some angles, and the
/// lashes' soft edges showed the room through the face. One texel less than
/// opaque keeps the alpha, in a 32-bit image or a DXT5 block (whose index 6
/// is clear where its first alpha is not above its second). No installs;
/// the surfaces need `--features rig` (proposed 2026-11-10, not yet
/// approved).
#[test]
fn opaque_alpha_channel_is_no_alpha() {
    use fmt_odyssey::texture::{Mip, PixelFormat, Texture};

    let image = |format: PixelFormat, data: Vec<u8>| Texture {
        format,
        layers: vec![vec![Mip {
            width: 4,
            height: 4,
            data,
        }]],
        cube: false,
        txi: Default::default(),
        bottom_up: true,
        missing_mips: 0,
        declared_size: None,
        mips_stored: true,
        header_key: None,
    };
    let rgba = |last: u8| {
        let mut data = [200, 200, 200, 255].repeat(16);
        data[63] = last;
        image(PixelFormat::Rgba8, data)
    };
    // A DXT5 block: its two alphas, every texel's 3-bit index (0 for the
    // first alpha), then any colour.
    let dxt5 = |a0: u8, a1: u8, last_index: u64| {
        let mut data = vec![a0, a1];
        data.extend_from_slice(&(last_index << 45).to_le_bytes()[..6]);
        data.extend_from_slice(&[0xff; 8]);
        image(PixelFormat::Dxt5, data)
    };
    for (what, texture, alpha) in [
        ("32-bit, opaque", rgba(255), false),
        ("32-bit, a texel short of opaque", rgba(254), true),
        ("DXT5, both alphas opaque", dxt5(255, 255, 7), false),
        ("DXT5, its clear index used", dxt5(255, 255, 6), true),
        ("DXT5, first alpha only", dxt5(255, 0, 0), false),
        ("DXT5, second alpha used", dxt5(255, 0, 1), true),
    ] {
        assert_eq!(texture.has_alpha(), alpha, "{what}");
    }
    #[cfg(not(feature = "rig"))]
    println!("opaque_alpha_channel_is_no_alpha's surfaces skipped: run with --features rig");
    #[cfg(feature = "rig")]
    {
        use asset_odyssey::texture::TextureIr;
        use kjk_game::material::{Surface, surface};
        for (texture, drawn) in [
            (rgba(255), Surface::Opaque),
            (rgba(254), Surface::OpaqueAlpha),
        ] {
            let facts = TextureIr::from_texture(&texture, None)
                .expect("it decodes")
                .facts;
            assert_eq!(surface((0, true), 1.0, (Some(&facts), &[&facts])), drawn);
        }
    }
}

/// A lightmapped mesh is cut out by its diffuse's alpha, whatever its
/// lightmap's (`kjk_game::material::surface`): High Quality Skyboxes II's
/// Taris building cards (`m02aa_10b`, DXT5 over a lightmap with none) drew
/// their hidden black field and the author's mark. A lightmap's own alpha
/// counts only when no diffuse loaded, as before. Needs `--features rig`;
/// no installs (proposed 2026-11-08, not yet approved).
#[test]
fn lightmapped_cut_out_by_diffuse() {
    #[cfg(not(feature = "rig"))]
    println!("lightmapped_cut_out_by_diffuse skipped: run with --features rig");
    #[cfg(feature = "rig")]
    {
        use asset_odyssey::texture::TextureFacts;
        use kjk_game::material::{Surface, surface};

        let with_alpha = TextureFacts {
            alpha: true,
            ..TextureFacts::default()
        };
        let without = TextureFacts::default();
        for (diffuse, lightmap, expected) in [
            (Some(&with_alpha), Some(&without), Surface::OpaqueAlpha),
            (Some(&without), Some(&with_alpha), Surface::Opaque),
            (Some(&with_alpha), None, Surface::OpaqueAlpha),
            (None, Some(&with_alpha), Surface::OpaqueAlpha),
            (None, Some(&without), Surface::Opaque),
        ] {
            let loaded: Vec<_> = [diffuse, lightmap].into_iter().flatten().collect();
            assert_eq!(
                surface((0, false), 1.0, (diffuse, &loaded)),
                expected,
                "diffuse {diffuse:?}, lightmap {lightmap:?}"
            );
        }
    }
}

/// A texture whose TXI says `wateralpha` below 1 and names a bump map and an
/// env map is drawn as water (`kjk_game::material::water`), blended,
/// whatever its own alpha and the mesh's. The TXI of Dantooine's river
/// (`dan_water03n`, a DXT1 without alpha) is the example. Without
/// `wateralpha`, or with it at 1, the texture is drawn as before. Needs
/// `--features rig`; no installs (proposed 2026-11-26, not yet approved).
#[test]
fn water_textures_drawn_as_water() {
    #[cfg(not(feature = "rig"))]
    println!("water_textures_drawn_as_water skipped: run with --features rig");
    #[cfg(feature = "rig")]
    {
        use asset_odyssey::texture::TextureFacts;
        use fmt_odyssey::txi::Txi;
        use kjk_game::material::{Surface, surface, water};

        let river = "wateralpha 0.75\nbumpyshinytexture CM_dskN\nbumpmaptexture DAN_water03Nb\n";
        for (txi, expected, drawn) in [
            (river, Some((0.75, "dan_water03nb")), Surface::Blend),
            (
                "wateralpha 1\nbumpyshinytexture CM_dskN\nbumpmaptexture DAN_water03Nb\n",
                None,
                Surface::Opaque,
            ),
            (
                "bumpyshinytexture CM_dskN\nbumpmaptexture DAN_water03Nb\n",
                None,
                Surface::Opaque,
            ),
            (
                "wateralpha 0.75\nbumpmaptexture DAN_water03Nb\n",
                None,
                Surface::Opaque,
            ),
        ] {
            let facts = TextureFacts::from_txi(&Txi::parse(txi.as_bytes()), false);
            assert_eq!(water(Some(&facts)), expected, "{txi:?}");
            assert_eq!(
                surface((0, false), 1.0, (Some(&facts), &[&facts])),
                drawn,
                "{txi:?}"
            );
        }
    }
}

/// Which copy of a resource the games read (`vfs::probes`, journal
/// 2026-11-05-override-precedence): `override/` over a module's own, a
/// table in `Override/` over the global RIM's (proposed and approved 2026-11-12), a
/// `.mod` standing for its RIMs and `_dlg.erf`, `patch.erf` over a module,
/// TSL's override subfolders one level down, co-op's check covering just
/// the override files read. On installs written there; no
/// installs needed (approved 2026-11-05). A texture held as both a TPC and
/// a TGA loads the copy the games load (`texture_formats`, proposed
/// 2026-11-24, not yet approved). The conversations in the override
/// folders are listed, the game's and the Workshop items', and none of a
/// module's own (`override_conversations`, proposed 2026-11-27, not yet
/// approved).
#[test]
fn mod_precedence() {
    probed("precedence", &vfs::probes::probes(), 5);
}

/// The games' data as co-op compares it (`vfs::fingerprint`): what a play
/// leaves in JA's `base/` (saves, screenshots, demos, settings, logs, the
/// game's libraries, folder metadata) is not game data, a model's
/// `animation.cfg` is; a patched archive is named by itself; twelve mod
/// archives stay within a handshake's groups; a file browser's metadata in
/// KOTOR's folders is not game data either. No installs (approved
/// 2026-10-30).
#[test]
fn coop_data_check() {
    use vfs::fingerprint::{Fingerprint, MAX_WORLD_GROUPS, fingerprint};
    use vfs::{DirIndex, Game};

    // A data root holding `files` (path under `folder`, contents).
    let print = |game: Game, name: &str, folder: &str, files: &[(&str, &str)]| -> Fingerprint {
        let root = std::env::temp_dir().join(format!(
            "kjk-coop-data-{}-{}-{name}",
            std::process::id(),
            game.key()
        ));
        let _ = std::fs::remove_dir_all(&root);
        for (path, contents) in files {
            let path = root.join(folder).join(path);
            std::fs::create_dir_all(path.parent().expect("under the root")).expect("a folder");
            std::fs::write(path, contents).expect("a file");
        }
        let index = DirIndex::build(&root).expect("the index");
        let print = fingerprint(game, &index, None).expect("the fingerprint");
        std::fs::remove_dir_all(&root).expect("cleaned up");
        print
    };
    let ja = |name: &str, files: &[(&str, &str)]| print(Game::JediAcademy, name, "base", files);
    let stock = [
        ("assets0.pk3", "zero"),
        ("assets1.pk3", "one"),
        ("models/players/kyle/model.glm", "kyle"),
        (
            "models/players/_humanoid/animation.cfg",
            "BOTH_DEATH1 0 21 -1 20",
        ),
    ];
    let played = [
        ("saves/auto.sav", "save"),
        ("screenshots/shot0001.jpg", "shot"),
        ("demos/duel.dm_26", "demo"),
        ("jaconfig.cfg", "seta r_mode 4"),
        ("qconsole.log", "log"),
        ("jampgamex86.dll", "dll"),
        ("cgame.dylib", "dylib"),
        ("jampgame.bundle/contents/macos/jampgame", "bundle"),
        (".ds_store", "finder"),
    ];

    let fresh = ja("fresh", &stock);
    let after_a_play = ja("played", &[&stock[..], &played[..]].concat());
    assert_eq!(fresh.world(), after_a_play.world(), "a played-in base/");
    assert_eq!(after_a_play.files, stock.len(), "the files covered");

    let patched = stock.map(|(path, contents)| {
        (
            path,
            if path == "assets1.pk3" {
                "patched"
            } else {
                contents
            },
        )
    });
    let (host, other) = (fresh.world(), ja("patched", &patched).world());
    let differ: Vec<&str> = host
        .groups
        .iter()
        .filter(|group| !other.groups.contains(group))
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(differ, ["base/assets1.pk3"], "the groups that differ");

    let names: Vec<String> = (0..12).map(|n| format!("mod{n:02}.pk3")).collect();
    let mods: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "mod")).collect();
    let world = ja("mods", &mods).world();
    let groups: Vec<&str> = world.groups.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(groups.len(), MAX_WORLD_GROUPS, "twelve archives' groups");
    assert_eq!(groups[0], "base", "the archives past the seventh");
    assert_eq!(
        groups[MAX_WORLD_GROUPS - 1],
        "base/mod06.pk3",
        "the seventh"
    );

    let kotor = [
        ("chitin.key", "key"),
        ("dialog.tlk", "tlk"),
        ("override/appearance.2da", "2DA V2.b"),
        ("modules/end_m01aa.rim", "rim"),
    ];
    let browsed = [
        ("override/.ds_store", "finder"),
        ("override/thumbs.db", "explorer"),
        ("modules/desktop.ini", "explorer"),
    ];
    let fresh = print(Game::Kotor1, "fresh", "", &kotor);
    let browsed = print(
        Game::Kotor1,
        "browsed",
        "",
        &[&kotor[..], &browsed[..]].concat(),
    );
    assert_eq!(fresh.world(), browsed.world(), "KOTOR's browsed folders");
    assert_eq!(browsed.files, kotor.len(), "KOTOR's files covered");
}

/// The store's cap (`store::Store::cap`), which holds a game's area bakes
/// to a size: the least recently used go first, one read again counting as
/// new, down to the size; the most recent stays even alone over it; other
/// kinds are untouched. No installs (proposed 2026-11-03).
#[test]
fn store_cap() {
    let root = std::env::temp_dir().join(format!("kjk-store-cap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let store = store::Store::at(&root);
    let kind = "bake/k1/area-v1";
    let keys = [b"x", b"y", b"z"].map(|input| store::Key::of("cap-v1", &[input]));
    let now = std::time::SystemTime::now();
    // Made three, two and one hours ago, ten bytes each.
    for (hours, key) in (1..=3).rev().zip(&keys) {
        let path = store.put(kind, key, &[0; 10]).expect("put");
        std::fs::File::options()
            .append(true)
            .open(&path)
            .and_then(|file| file.set_modified(now - std::time::Duration::from_secs(hours * 3600)))
            .expect("aged");
    }
    let other = store
        .put("bake/k1/library-v1", &keys[0], &[0; 10])
        .expect("put");
    assert!(store.get(kind, &keys[0]).is_some(), "the oldest read again");
    // Looked at by path: a read would mark them used.
    let kept = || keys.each_ref().map(|key| store.path(kind, key).exists());

    let removed = store.cap(kind, 25).expect("capped");
    assert_eq!((removed.files, removed.bytes), (1, 10));
    assert_eq!(kept(), [true, false, true], "the least recently used went");

    let removed = store.cap(kind, 0).expect("capped");
    assert_eq!(removed.files, 1);
    assert_eq!(kept(), [true, false, false], "the most recent stays");
    assert!(other.exists(), "another kind untouched");
    let _ = std::fs::remove_dir_all(&root);
}

/// The store's gc (`store::Store::gc`) leaves the installed lighting
/// download alone. The download's folder holds folders named like kinds
/// and like formats, and files of every age, and gc keeps them all. It
/// still removes an old format of a kind that a newer one replaced. No
/// installs (approved 2026-11-23).
#[test]
fn store_keeps_lighting() {
    let root = std::env::temp_dir().join(format!("kjk-store-gc-lighting-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let store = store::Store::at(&root);
    let key = store::Key::of("test", &[b"bytes"]);
    // An old format of a kind, superseded by a newer one.
    store.put("bake-v1", &key, b"old").unwrap();
    store.put("bake-v2", &key, b"new").unwrap();
    // The lighting download, with folders that look like kinds and
    // like formats, and a file of every age.
    let lighting = root.join(store::LIGHTING);
    let installed = lighting.join("tsl").join("411dxn");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(installed.join("fingerprint.txt"), "area 411dxn").unwrap();
    let keyed = lighting.join("ab-v1").join("cd");
    std::fs::create_dir_all(&keyed).unwrap();
    std::fs::write(keyed.join("x"), "kept").unwrap();
    std::fs::create_dir_all(lighting.join("ab-v2").join("ef")).unwrap();
    let collected = store.gc(std::time::Duration::ZERO, false).unwrap();
    assert!(installed.join("fingerprint.txt").is_file());
    assert!(keyed.join("x").is_file());
    assert!(!store.path("bake-v1", &key).exists());
    assert!(
        collected
            .folders
            .iter()
            .all(|folder| !folder.starts_with(&lighting))
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// Areas' grass and weather from the ARE (`docs/GRASS-WEATHER.md`):
/// a module made here reads its grass texture, density, size and variant
/// chances, none without a texture, its weather chances and wind, and the
/// rooms it keeps dry. No installs (proposed 2026-10-07).
#[test]
fn area_grass_and_weather() {
    probed(
        "area grass and weather",
        &asset_odyssey::module::probes(),
        5,
    );
}

/// A GIT creature whose template the module lacks, and which has no
/// appearance of its own, is not placed, as the original game places none.
/// One with an appearance of its own is still placed. No installs (issue
/// 478, the unseen iriaz of Restored Content for K1CP).
#[test]
fn creatures_without_a_template() {
    probed(
        "creatures without a template",
        &asset_odyssey::module::placement_probes(),
        2,
    );
}

/// A trigger leads to the module it names only when its `Type` is 1 (an
/// area transition), or when it has no `Type`. Any other trigger runs its
/// `OnEnter`, as both executables do. No installs. The bug was KOTOR 1
/// Restoration's conversation triggers in the Vulkar base, which were
/// taken for exits (https://github.com/kjk-engine/kjk/issues/1054).
/// The test was proposed on 2026-12-05, and David approved it on
/// 2026-12-05.
#[test]
fn triggers_lead_out_by_type() {
    probed(
        "triggers lead out by type",
        &asset_odyssey::module::transition_probes(),
        1,
    );
}

/// A room's grass faces and clusters (`docs/GRASS-WEATHER.md`): from
/// a room model made here, the faces of its AABB mesh whose material is grassy
/// (none without the AABB or a grassy material), at the node's offset; on each
/// `trunc(area × density)` clusters, none on a thin face, the same every time
/// and different when the room moves, each with its turn, quarter and size in
/// range; and the C library's `rand` giving 41, 18467, 6334 from seed 1. No
/// installs (proposed 2026-10-08).
#[test]
fn grass_placement() {
    probed("grass placement", &asset_odyssey::grass::probes(), 10);
}

/// An area's weather from its chances (`docs/GRASS-WEATHER.md`): rain
/// over snow over lightning, running while a roll of 0 to 99 is under the
/// chance used, so a Dxun-like area has rain with lightning, a polar one snow,
/// a lightning-only one (Malachor) lightning without a fall, a dry one nothing,
/// and a half-chance area rain below 50 and none from 50, with its wind
/// whatever the roll; and the roll of each 300 s the same for a resref in any
/// case and in range, and over 1000 epochs at chance 50 a fair coin: under 50
/// for 40 to 60 % of them, the weather changing at over a quarter of the
/// steps. No installs (proposed 2026-10-08).
#[test]
fn weather_rolls() {
    probed("weather rolls", &asset_odyssey::weather::probes(), 7);
}

/// The same facts in the games' own areas: TSL's Dxun landing has rain and
/// lightning with some rooms dry and some wet, its Telos area snow, and K1's
/// Dantooine area no rain, snow or lightning and the grass `lda_grass2`. Skips
/// a game that is not installed (proposed 2026-10-07).
#[test]
fn area_grass_and_weather_in_the_games() {
    let discovery = discovery();
    for (game, module) in [
        (vfs::Game::Kotor2, "401dxn"),
        (vfs::Game::Kotor2, "261tel"),
        (vfs::Game::Kotor1, "danm14aa"),
    ] {
        if discovery.get(game).is_none() {
            println!(
                "{module} skipped: no KOTOR install (set {} in .env)",
                game.env_var()
            );
            continue;
        }
        let source = module_source(&discovery, game, module).expect("it opens");
        probed(
            module,
            &asset_odyssey::module::install_probes(module, &source),
            1,
        );
    }
}

/// Prints `checks` and fails on any that did not pass, or on fewer than
/// `at_least` (probes gone missing).
fn passed(what: &str, checks: &[script_ncs::probes::Check], at_least: usize) {
    for check in checks {
        let mark = if check.ok { "ok  " } else { "FAIL" };
        println!("{mark} {}: {}", check.name, check.detail);
    }
    let failed: Vec<&str> = checks.iter().filter(|c| !c.ok).map(|c| c.name).collect();
    assert!(checks.len() >= at_least, "{what} probes went missing");
    assert!(failed.is_empty(), "{what} probes failed: {failed:?}");
}

/// `passed` for checks named with a result each.
fn probed<N: AsRef<str>>(what: &str, checks: &[(N, Result<String, String>)], at_least: usize) {
    for (name, result) in checks {
        let name = name.as_ref();
        match result {
            Ok(detail) => println!("ok   {name}: {detail}"),
            Err(detail) => println!("FAIL {name}: {detail}"),
        }
    }
    let failed: Vec<&str> = checks
        .iter()
        .filter(|(_, result)| result.is_err())
        .map(|(name, _)| name.as_ref())
        .collect();
    assert!(checks.len() >= at_least, "{what} probes went missing");
    assert!(failed.is_empty(), "{what} probes failed: {failed:?}");
}

/// The formats conversations read, from bytes made here: a DLG written as
/// a GFF and read back, a LIP's shapes held and blended, a PCM WAV's and
/// KOTOR's MP3-behind-a-RIFF voice file's lengths.
#[test]
fn dialogue_formats() {
    passed(
        "dialogue format",
        &sim::script::dialogue_probes::formats(),
        4,
    );
}

/// The talk-table lines a level's digest holds: those its scripts may read,
/// as they read them, so tables differing only in lines no script names
/// (Aspyr's Mac K1 table and the Windows one: an options screen's text)
/// make the same levels, and a named line changed moves the digest. A guest
/// whose library is not the host's is told whether its voice files, its
/// `dialog.tlk` or its scripts differ (`named_difference`, added and
/// approved 2026-11-15). A line of only spaces, a line with no text and an empty line
/// read alike and make the same digest, so Aspyr's Mac and Windows K1
/// tables make the same levels (`blank_lines`, proposed 2026-11-15,
/// approved on 2026-11-16). No installs (approved 2026-11-05).
#[test]
fn talk_lines_digest() {
    passed("talk lines", &sim::script::dialogue_probes::talk(), 3);
}

/// What conversations keep: answer bytes (a count that moves, so a repeated
/// command answers once), and the scripts' state and the snapshot's view
/// of conversations through their encodings.
#[test]
fn dialogue_state() {
    passed("dialogue state", &sim::script::dialogue_probes::kept(), 4);
}

/// K1's Sandral and Matale quarrel (`sim::persuade_roll_probes`, also
/// `kjk sim probes --only "persuade roll"`, `QUIRKS.md` Q-0764), on the
/// proving ground with a conversation shaped as `dan14_cutscene` is. With
/// the persuade roll set to fail, `dan14_cutscene` shows "[Failure]" and
/// goes on. The same conversation under another name ends after
/// "[Success]". With the roll set to pass, both show "[Success]" and then
/// Rahasia's line. A `dan14_cutscene` whose persuade reply has another
/// talk-table line is left as it is. Proposed 2026-12-04, awaiting
/// approval. The sim alone.
#[test]
fn persuade_roll() {
    probed("persuade roll", &sim::persuade_roll_probes::probes(), 5);
}

/// A save against a module whose placements changed: where each old number
/// stands in the new list, the roster's encoding, and saves loaded and
/// modules left entered again on the proving ground after a placement was
/// inserted, removed or added (the save migrations design, 3c).
#[test]
fn reconcile_numbers() {
    passed("reconcile", &sim::reconcile_probes::checks(), 15);
    passed("reconcile at load", &sim::reconcile_probes::loads(), 17);
}

/// K1's Endar Spire, headless, answering through seat 0's command as
/// `kjk dialogue run` does: Trask walks up and his opening plays to
/// "Okay." with the first reply each time (the class checks choose the
/// scoundrel's lines for the dev soldier); Carth's comm call plays on
/// entering the Starboard Section. Needs a K1 install, else skipped.
#[test]
fn dialogue_endar_spire() {
    let discovery = discovery();
    if discovery.get(vfs::Game::Kotor1).is_none() {
        println!("skipped: no KOTOR install (set KJK_KOTOR1 in .env)");
        return;
    }
    let trask = conversation(&discovery, "end_m01aa", 70);
    println!("end_m01aa: {trask:?}");
    assert_eq!(
        trask,
        [
            "end_trask01 E54",
            "end_trask01 E55",
            "end_trask01 E57",
            "end_trask01 E58",
            "end_trask01 E61",
            "end_trask01 E62",
            "end_trask01 E63",
            "end_trask01 E64",
            "end_trask01 E65",
            "end_trask01 E73",
            "end_trask01 ends",
        ]
        .map(String::from)
    );
    let carth = conversation(&discovery, "end_m01ab", 20);
    println!("end_m01ab: {carth:?}");
    assert_eq!(
        carth,
        ["end_carth001 E6", "end_carth001 E7", "end_carth001 ends"].map(String::from)
    );
}

/// `module` of K1 stepped `seconds` for one player who answers each offer
/// with its first reply once the line has played: the lines shown and the
/// ends, in order (conversations that end before saying anything left
/// out).
fn conversation(discovery: &vfs::Discovery, module: &str, seconds: u64) -> Vec<String> {
    use sim::script::dialogue::{Line, Pick, answer};
    let source = module_source(discovery, vfs::Game::Kotor1, module).expect("the module opens");
    let request = session::Request::new("k1", module, None, 1);
    let anims = std::sync::Arc::new(sim::motion::AnimTable::stand_in());
    let plan = session::plan(&source, &request, anims).expect("the module plans");
    let config = sim::WorldConfig {
        seed: 1,
        seats: 1,
        wanderers: 0,
        spawn: [0.0; 3],
        yaw: 0.0,
        sheet: sim::combat::Sheet::dev_soldier(),
        guests: sim::Guests::Avatars,
    };
    let mut world = sim::SimWorld::new(config, sim::Level::arena()).expect("a world");
    plan.commit(&mut world).expect("the module installs");
    let rate = sim::TickRate::default();
    let (mut reply, mut answered) = (0, std::collections::BTreeSet::new());
    for tick in 1..=seconds * u64::from(sim::TICK_HZ) {
        let mut input = sim::TickInput::default();
        let command = sim::Command {
            reply,
            ..sim::Command::default()
        };
        input.insert(sim::Seat(0), command);
        let snapshot = sim::step(
            &mut world,
            tick,
            &input,
            rate.msec(tick),
            sim::StepReason::Authority,
        );
        let waiting = snapshot.talk.conversations.iter().any(|c| {
            c.until_ms == u64::MAX && !c.replies.is_empty() && answered.insert((c.id, c.shown_ms))
        });
        if waiting {
            reply = answer(reply, Pick::Reply(0));
        }
    }
    let talk = &world.script_report().talk;
    let spoke: std::collections::BTreeSet<u32> = talk
        .iter()
        .filter_map(|line| match line {
            Line::Entry { id, .. } => Some(*id),
            _ => None,
        })
        .collect();
    talk.iter()
        .filter_map(|line| match line {
            Line::Entry { dialog, entry, .. } => Some(format!("{dialog} E{entry}")),
            Line::Ended { id, dialog, .. } if spoke.contains(id) => Some(format!("{dialog} ends")),
            _ => None,
        })
        .collect()
}

/// The UI catalogue (docs/UI-CATALOGUE.md). The rules are
/// `ui::catalogue::check`'s. Every module of
/// `ui::screens` has a story file in `data/ui/stories`, and every story file
/// is a module's. Each file reads, with a known status, and each story opens
/// its screen on an empty view-model or on its capture, or names the screen
/// over play (`ui::catalogue::PLAY`). Each capture of play a story names is
/// in `data/ui/captures`, reads, reads the same once written again, was
/// taken in the game it is named for, and was taken with its input: the
/// mouse for `capture`, a pad for `pad_capture`. A story with captures has
/// one for each game it is drawn on (both by default), with each input. It
/// needs no game data: the lines of the talk table a capture names are read
/// as stand-in words.
#[test]
fn ui_catalogue() {
    use ui::catalogue::Problem;
    let problems = ui::catalogue::check(
        &ui::catalogue::folder(),
        &ui::catalogue::captures(),
        &ui::catalogue::SCREEN_MODULES,
    );
    let unread: Vec<&String> = (problems.iter())
        .filter_map(|problem| match problem {
            Problem::Unread(why) => Some(why),
            _ => None,
        })
        .collect();
    assert!(unread.is_empty(), "the story files read: {unread:?}");
    let of = |kind: fn(&Problem) -> bool| -> Vec<String> {
        (problems.iter())
            .filter(|problem| kind(problem))
            .map(ToString::to_string)
            .collect()
    };
    let missing = of(|problem| matches!(problem, Problem::NoStories(_)));
    let stray = of(|problem| matches!(problem, Problem::Stray(_)));
    assert!(
        missing.is_empty(),
        "screen modules with no story file: {missing:?}"
    );
    assert!(
        stray.is_empty(),
        "story files of no screen module: {stray:?}"
    );
    let unopened = of(|problem| matches!(problem, Problem::Unopened { .. }));
    assert!(
        unopened.is_empty(),
        "stories whose screen does not open: {unopened:?}"
    );
    let bad_captures = of(|problem| matches!(problem, Problem::Capture { .. }));
    assert!(bad_captures.is_empty(), "captures: {bad_captures:?}");
    let files = ui::catalogue::read_all(&ui::catalogue::folder()).expect("the story files read");
    println!(
        "{} modules, {} stories",
        files.len(),
        files.iter().map(|file| file.stories.len()).sum::<usize>()
    );
}

/// KOTOR's layouts and fonts (`kjk gui probes`): layouts, fonts and
/// screens built here, each drawn and checked. With KOTOR installs, every
/// `.gui` of every layer parses and paints with no unknown control kind
/// and no missing font, and K1's with no missing texture (`kjk gui
/// sweep`). The feats step's `feat_after_pick` check was added and approved
/// on 2026-11-12. It opens a feat once another pick of the same level that
/// it needs is made. The level-up checks were changed and approved the same
/// day (issue 339). They build on the character's own scores, not on the
/// scores its items add. The `skill_bonuses` check was added and approved
/// on 2026-11-12. The skills page shows a skill's own
/// ranks, its bonus and its total, and the character page colours a score
/// that items raise. The `hud_action_bar` check was added and approved on
/// 2026-11-15. The HUD draws the action bar in KOTOR 2's action slots,
/// four slots on a controller and six on the keyboard, each with its key.
/// A slot the character cannot use has its icon dimmed, an empty slot shows
/// its frame and key only, and a key left unbound draws nothing. The
/// `power_wheel_drawn` check was added on 2026-11-15. The power wheel draws
/// its highlighted entry 1.2 times as large as the others and an arc of
/// items beyond the ring. A wheel with nothing to offer draws only its
/// centre label and its key. The action bar setup checks were added on
/// 2026-11-15 and changed the same day, when the setup page became a grid
/// of icons. They are `put_by_key`, `clear_slot`, `hide_power`,
/// `pad_two_step`, `drag_icon_to_slot`, `drag_slot_to_slot`,
/// `bar_setup_layout`, `info_box_follows_pointer`,
/// `member_change_forgets_choice`, `others_bar_untouched`,
/// `abilities_opens_bar_setup` and `back_to_abilities`. A power, feat attack
/// or item dragged onto a slot goes there. A slot dragged onto another slot
/// moves or swaps, and a slot dragged off the slots is cleared. A slot's key
/// puts the icon under the pointer in that slot. A right click, H or Y
/// hides a power from the wheel or shows it again. The info box names what
/// is under the pointer and gives its description, and a hidden power's
/// description starts with a sentence that says so. Only a hidden power's
/// icon is grey on the setup page. Nothing is sent for a member that
/// another player dresses, and showing another member forgets a chosen icon
/// and a drag. The checks `hidden_icon_grey` and `power_wheel_dimmed_grey`
/// were added the same day. A disabled icon is drawn faded and grey on the
/// HUD's bar and on the wheel. On the setup page, only a hidden power's icon
/// is grey. Dimmed list rows on other screens are only faded, as before.
/// A painter asked for marks leaves one for each control, where it was
/// drawn and with the words it set, and draws nothing differently
/// (`tree_marks`). The focus moves along a `MOVETO` link, else to the
/// nearest control that way (`tree_focus_links`).
#[test]
fn gui_layouts() {
    let checks = ui::probes::all();
    for check in &checks {
        let mark = if check.ok { "ok  " } else { "FAIL" };
        println!("{mark} {}: {}", check.name, check.detail);
    }
    let failed: Vec<&str> = checks.iter().filter(|c| !c.ok).map(|c| c.name).collect();
    assert!(checks.len() >= 75, "probes went missing");
    assert!(failed.is_empty(), "gui probes failed: {failed:?}");

    let discovery = discovery();
    for game in [vfs::Game::Kotor1, vfs::Game::Kotor2] {
        if discovery.get(game).is_none() {
            println!("{}: no install, skipped", game.key());
            continue;
        }
        let sweep = ui::sweep::sweep_install(&discovery, game).expect("the install opens");
        let textures = sweep.refusals.get("texture").map_or(0, Vec::len);
        println!(
            "{}: {} layouts, {} missing textures",
            game.key(),
            sweep.layouts,
            textures
        );
        assert!(sweep.layouts > 80, "{}: too few layouts", game.key());
        // K1's textures all resolve but those the game fills at run time
        // (`ui::sweep::PLACEHOLDERS`).
        assert!(
            sweep.passes(game),
            "{}: parse {:?}, kinds {:?}, refusals {:?}",
            game.key(),
            sweep.failed,
            sweep.unknown_kinds,
            sweep.refusals
        );
    }
}

/// Issue 165: an item whose template only a module's own archives hold
/// (Tatooine's star map datapad, the Sand People's chieftain's gift, Brejik's
/// prizes) shows its name and description in every other module, as KOTOR's
/// save keeps it whole; it had shown its resref. Read on the Ebon Hawk
/// (`ui::assets::GuiAssets::item`, its template found in its module's own
/// archives).
#[test]
fn carried_story_items_named() {
    const CARRIED: [&str; 16] = [
        "tat_starpad",
        "tat17_racebond",
        "tat20aa_westmap",
        "tat20_gaffichief",
        "tat17_huntpermit",
        "tat17_wraidplate",
        "tat17_datapad",
        "tat18_wraidplate",
        "dan_starpad",
        "dan16_key001",
        "g_mandat1",
        "dan_map1",
        "dan_map2",
        "tar03_brejikband",
        "tar03_brejikglov",
        "tar03_brejikbelt",
    ];
    let discovery = discovery();
    if discovery.get(vfs::Game::Kotor1).is_none() {
        println!("k1: no install, skipped");
        return;
    }
    let mut assets =
        ui::assets::GuiAssets::open(&discovery, vfs::Game::Kotor1).expect("the install opens");
    assets.enter_module("ebo_m12aa");
    let unnamed: Vec<&str> = CARRIED
        .into_iter()
        .filter(|template| {
            assets.item(template).is_none_or(|look| {
                println!("{template}: {}", String::from_utf8_lossy(&look.name));
                // The hunter's licence has no description in K1's data.
                look.name == template.as_bytes()
                    || (look.description.is_empty() && *template != "tat17_huntpermit")
            })
        })
        .collect();
    assert!(
        unnamed.is_empty(),
        "shown by resref or undescribed: {unnamed:?}"
    );
}

/// Containers (I21's loot): two seats at one container and one out of
/// reach (`sim::containers::probes`): the contested first item goes to
/// the lower seat and the other is told it is gone, taking everything left
/// works once, out of reach and closed are refused, what a script gave a
/// container is shown with its own items while it is held open, a save
/// loads with no container held open, and two runs end the same. The sim
/// alone, no window, no install.
#[test]
fn ui_loot() {
    probed("loot", &sim::containers::probes(), 5);
}

/// TSL's party rules (`sim::tsl_probes`): natural healing and its hold,
/// influence, puppets, forfeits, the puppet's follow, Bao-Dur met and the
/// lines it names, alignment following influence, and a companion spawned
/// twice in one script standing once (`spawned_twice_is_one`, Bao-Dur
/// joining on Telos), and the player restrict mode ending with its module
/// (`restrict_mode_ends_with_module`: the asteroid walk's had held the
/// AI idle on Telos), and the restrict mode holding the player back
/// (`restrict_mode_holds_the_player`: no jump, no attack, the weapon put
/// away and a weapon change refused in the games' suit sections; approved
/// 2026-11-12), and a
/// minigame's area taking no companions
/// (`minigame_takes_no_companions`: Peragus's hangar turret), and the
/// party selection screen's exit script told the party was accepted
/// (`party_screen_accepted`: the Ebon Hawk's ramp on Dantooine) or that the
/// player backed out (`party_screen_cancelled`: the ramp stays aboard),
/// and the party selection screen opened in play changing the party in
/// both games but not in an unescapable area (a script's or the ARE's),
/// nor in K1 while the party is apart or an enemy sees it
/// (`party_changed_in_play`: Luxa's arms deal on Telos, both issue 317,
/// approved 2026-11-12; its K1 cases and ARE cases, from the K1 report
/// "Party Selection Screen Issues", approved on 2026-11-16), and the
/// area's iteration passing over the dead (`area_iteration_skips_the_dead`:
/// the battle of Khoonda's end), and a companion spawned again while its
/// creature is here being that creature (`spawned_again_is_the_same`:
/// Atton's warning on Nar Shaddaa), and `k_align_movie` run as the status
/// summary closes (`summary_closed_runs_align_movie`: Visas Marr's
/// arrival), and each game's local boolean slots (K1's 96, TSL's 160:
/// `local_booleans_k1`, `local_booleans_tsl`), and the player's own
/// character kept out of `ChangeToStandardFaction` in TSL
/// (`pc_faction_tsl`: Dxun's battle circle), and a creature a script makes
/// and turns hostile at once standing up hostile
/// (`made_creature_turned_hostile`: the Exchange's Gamorreans on Telos;
/// added and approved 2026-11-14), its joining the party afterwards in the
/// same script taking it into the party's faction
/// (`made_hostile_then_joined`), and a sheet a script set on it in the step
/// being the one it stands up with (`made_sheet_set_in_the_step`; these two
/// added and approved 2026-11-14), and a companion already available not
/// made available again, its creature kept by the party table
/// (`available_again_refused`: TSLRCM's Iziz arrival and Mandalore, issue
/// 396; added and approved 2026-11-14). The sim alone, on the
/// proving ground.
#[test]
fn tsl_party_rules() {
    probed("tsl", &sim::tsl_probes::probes(), 35);
}

/// The routines override mods call that the games' own scripts rarely do
/// (`sim::routine_probes`): the maths routines' bits as both executables'
/// handler gives them (degrees, `f32` steps, zeros out of a domain), the
/// string routines as `CExoString` and `atof` work them, and in a world of
/// three creatures the faction walk, leader and change, the sheet getters,
/// an item's worth, floating text, six effects, `ActionUseFeat` and
/// `ActionEquipMostEffectiveArmor`; TSLRCM's last ones (a forced follow,
/// the module's player death and `GetLastPlayerDied`, the autosave and
/// swoop screen asked), a pick-up and a put-down, and invisibility, damage
/// reduction and damage shields; and K1's own scripts' last unbound ones
/// (inventories and their disturbance, item costs changed, damage by type,
/// a visual at a place, a party slot's creature, the music's volume, the
/// in-game page's script), and every minigame routine answered counted bound
/// (`kjk script check`). The sim alone, on the proving ground. At least 26
/// checks (raised from 18, approved by the owner 2026-11-06).
#[test]
fn mod_routines() {
    probed("mod routines", &sim::routine_probes::probes(), 26);
}

/// The dead's remains (KOTOR's body bags; `sim::remains::probes`), owner
/// 2026-10-05: on the proving ground a creature holding droppable items and
/// gold is killed, its body taken away after its appearance's delay and
/// fade (a script's destroy mid-fade leaving the fade to run: approved
/// 2026-10-10), and a placeable stands where it lay holding those items and the
/// gold, the target block finding it there (approved 2026-10-10); a save keeps it, the world loaded from it takes all and closes
/// it, and it goes; one a script keeps (`SetIsDestroyable(FALSE)`) leaves
/// no remains; one whose bag's row is a corpse (the rancor's) is never
/// taken away, its body lying under its remains through a save and a load
/// (added and approved 2026-11-16, issue 459); the player running through where one lies does not shove its
/// body (a corpse passes through bodies, JA's dead mask); two runs end the
/// same. The sim alone.
#[test]
fn corpse_remains() {
    probed("remains", &sim::remains::probes(), 11);
}

/// Items a module gives a resref of its own, and what a creature joining
/// brings (`sim::own_item_probes`), approved 2026-11-08: two modules'
/// `g_i_datapad002` (Calo Nord's journal, the Sith base's log) are two
/// items, each read as its own module's, never one stack; two of one
/// module's still stack; a companion joining puts what it carries in the
/// party's inventory (Mission's vibroblade) and keeps what it wears. The
/// script state alone. A module's own template replaces the shared one of
/// its resref, so a machine with the import step's templates and one
/// without build the same catalog (tar_m02ae's `ptar_sbpasscrd`, added and
/// approved 2026-11-15). Nine medpacs of ten and three more, made there or
/// moved there, are a stack of ten and a stack of two (`nearly_full`,
/// issue 705, proposed 2026-11-24, awaiting approval).
#[test]
fn own_items() {
    probed("own items", &sim::own_item_probes::probes(), 4);
}

/// `DestroyObject` as K1's engine takes it (`sim::destroys::probes`),
/// approved 2026-10-10: on the proving ground a destroyed thing leaves the
/// world at its delay and is drawn departing after: `bNoFade` takes a
/// creature away at once, unfaded; the defaults fade one out over a
/// second; a delay with `fDelayUntilFade` keeps it in the world to its
/// delay and draws it whole until the fade begins; a placeable fades too;
/// of two destroys in one step the sooner is kept; a fading one destroyed
/// again never comes back; a destroyed container does not open; a
/// destroyed beast strikes no more and is no one's target; a destroyed
/// creature does not block the way; a mid-fade snapshot round-trips and
/// loads; each run twice ends the same. Approved 2026-11-09: the player's
/// own character, destroyed by a script, stays (K1's Bek base night
/// destroys it while a companion leads). The sim alone.
#[test]
fn destroy_fades() {
    probed("destroys", &sim::destroys::probes(), 14);
}

/// Using an object (`docs/UI.md`): a seat's
/// `Action::Use` round-trips on the wire; on the proving ground the host
/// opens and closes the door within reach and not from afar, drops a
/// stale verb, runs the door's `OnOpen` once since the player's later
/// reopening of the door they closed is quiet (`QUIRKS.md` Q-0330a;
/// amended 2026-12-04 for issue 635, awaiting approval), opens a
/// container, fails a locked one (its script and the
/// "locked" line), uses a placeable, talks to a creature at conversation
/// range, and one behind a wall within it (KOTOR's conversation needs
/// no sight: Dantooine's Administrator across her desk), one on a ledge
/// above within it across the floor (Dxun's Kumus), refuses what a
/// wall hides and a door closed on someone; a K1
/// container's use runs its `OnUsed`, locked (no "locked" line) or opening;
/// scripts see who did it; Close is offered on an open door the player
/// could open again (QUIRKS.md Q-0330), not on one only scripts open, one
/// leading out or one broken open; a companion, led or driven by a player,
/// is a target, picked only clear ahead of the player, and never the target
/// of the player it is the body of; a placeable hung up a wall (Yavin
/// Station's door panels) is picked from the floor beneath it; a console
/// on a bench, or in its own solid body, is picked (Peragus); two runs
/// end the same. The sim alone.
#[test]
fn use_actions() {
    probed("use", &sim::uses::probes(), 44);
}

/// The crosshair on a placeable used from its action point (proposed
/// 2026-11-10, Lonna Vash's body in its force cage on Korriban): on the
/// proving ground a container behind the wall, its action point before the
/// wall, is picked looking straight at it and with soft aim; the same
/// container without an action point, or with its action point behind the
/// wall too, is not. The sim alone.
#[test]
fn crosshair_action_points() {
    probed(
        "crosshair action point",
        &sim::target::action_point_probes(),
        3,
    );
}

/// The crosshair past placeables (added and approved 2026-11-14, the
/// Ithorian in the Exchange's force cage on Telos): looking straight and
/// with soft aim, a prisoner inside a placeable cage of four walls is
/// picked, and so is a bystander behind a single placeable wall, as KOTOR's
/// line of sight for selection looks on past placeables; a creature behind
/// a wall of the level itself is not. A terminal set into a level wall, its
/// middle inside the wall, is picked and seen by a use. The sim alone.
#[test]
fn crosshair_into_cages() {
    probed("crosshair cage", &sim::target::cage_probes(), 5);
}

/// The crosshair on placeables' drawn meshes (proposed 2026-11-26, the
/// Yavin IV shuttle of the mod Echoes of the Republic, usable only from its
/// top): on a floor, a ship whose middle stands under its raised hull is
/// picked on its hull, also from where its middle is out of range, and
/// neither is picked without its drawn meshes. A creature before the hull
/// is picked over the ship, and one behind it is not. A camera inside the
/// hull looks out past it. The sim alone.
#[test]
fn crosshair_drawn_meshes() {
    probed("crosshair drawn", &sim::target::drawn_probes(), 5);
}

/// Bashing (`docs/COMBAT.md`): on the proving ground
/// the player's blow on the locked gate takes off what it is worth less the
/// gate's hardness and raises its `OnDamaged` with the player as damager;
/// a creature outside the party hurts nothing; nor does a weapon on what is
/// not locked, is plot, or out-hards it, though the one it out-hards hears
/// it was attacked (`OnMeleeAttacked`, not `OnDamaged`); a script's damage
/// hurts what is not plot; Min1HP holds at 1; the gate's hit points gone,
/// it breaks open and unlocked, and neither closes nor takes more. The
/// gate broken open runs its `OnOpen` with the player as its opener, and
/// not its `OnDeath`, as both games do for a door that damage breaks
/// (added and approved 2026-11-15, the Peragus dormitory wall); a grenade blast's hit breaks a locked safe; a creature whose
/// heartbeat asks `DoDoorAction(…, DOOR_ACTION_BASH)` breaks a locked box
/// beside it; the player holding attack at the locked gate breaks it with
/// its blaster, empty-handed with its fists, and with a stun baton (the
/// sim's own shots and punches); a baton with Door Cutting (TSL's plasma
/// torch) breaks a gate of hardness 100 a plain baton leaves whole; the
/// state round-trips; two runs end the same. A plot placeable of a hostile
/// appearance (K1's Star Forge stasis tanks) that the player aims at while
/// it is hostile raises its `OnMeleeAttacked` and takes no damage; one that
/// is not plot is hurt; one a script turned neutral is spared; a blow on a
/// second tank while the player aims elsewhere is no attack (added and
/// approved 2026-11-13, issue 366). The sim alone.
#[test]
fn bash_doors() {
    probed("bash", &sim::objects::probes(), 25);
}

/// Placeables' looks and the visuals on objects (proposed 2026-10-06, the
/// Star Forge's captive Jedi): on the proving ground a captive placed on
/// is used, and its `OnUsed` leaves it off (`PlayAnimation`) and puts a
/// drain beam on it from a placeable beside it, with the drain's flash; the
/// snapshot carries both and round-trips; the flash goes after a second,
/// the beam after its time; two runs end the same. A map that a script
/// activates and then loops (issue 516, the Star Maps) holds its activation
/// for its `off2on` clip's length before the loop starts. The sim alone.
#[test]
fn placeable_looks() {
    probed("placeable looks", &sim::visuals::probes(), 8);
}

/// The area's map in the sim (`docs/UI.md`): on
/// the proving ground a script's `SetMapPinEnabled` hides a waypoint's
/// note shown as placed and shows one hidden as placed; standing explores
/// the map's cells within reach and not the far ones, standing across the
/// room more; what is explored survives leaving the module and coming
/// back, and a save and load; `RevealMap` explores round a point,
/// `ExploreAreaForPlayer` the whole; the state round-trips; two runs end
/// the same. The sim alone.
#[test]
fn map_fog() {
    probed("map", &sim::charting::probes(), 11);
}

/// The games' scripts using objects (`docs/UI.md`):
/// on the proving ground a creature's `ActionUseObject` walks it to a panel
/// and the panel's `OnUsed` sees it as the user; another's
/// `ActionInteractObject` walks it to the shut door, which opens and runs
/// its `OnOpen` once with it as the opener; a lasting visual a spawn script
/// puts on is kept and gone once the heartbeat clears effects; a held use
/// runs a panel's `OnUsed` once, as KOTOR's click (again only once let go,
/// a click with it the same use); what the use key would act on
/// (`SimWorld::key_use`), aimed at the door, at a panel beside it and away,
/// is what a press then opens or uses, and nothing else; `GetHasSpell` is
/// a power known and paid for (K1's exe), not known alone; a silent shout
/// is heard within a creature's hearing, not across the area; a scripted run
/// given a creature thrown into the air is judged once it lands, and taken;
/// two runs end the same. The sim alone.
#[test]
fn use_scripts() {
    probed("script use", &sim::uses::script_probes(), 3);
}

/// Walking to a target (`docs/UI.md`): on the
/// proving ground the player, steered by `sim::target::Walk` in place of
/// its keys, walks from the entry to a panel out of reach and uses it on
/// arriving; its own forward key on the way cancels the walk and nothing is
/// used; two runs end the same; from beside the wall the player walks to
/// the gate's action point on its side (KOTOR's use range from a door's
/// walkmesh use position), off the wall's face, opens the gate, then closes
/// it with Close, its `OnClosed` heard; Dialog on a creature behind a
/// counter no walk comes round starts where the walk comes no nearer,
/// within a talk's reach, and not past it (issue 204). The sim alone.
#[test]
fn use_walk() {
    probed("walk", &sim::uses::walk_probes(), 10);
}

/// Security in one press (owner's playtest, 2026-10-25: "Security
/// sometimes needs two clicks to open a door"): on the proving ground the
/// player chooses Security once on a locked door from near, straight on,
/// at an angle, from afar and already running, with the door's scripts and
/// without; walked there where out of reach, it unlocks and opens the door
/// every time. The sim alone.
#[test]
fn security_walk() {
    probed("security walk", &sim::uses::security_walk_probes(), 7);
}

/// Traps and mines (`docs/COMBAT.md`), owner
/// 2026-10-04: KOTOR's detect, disarm, recover and lay rules at fixed
/// rolls, and on the proving ground a mine detected, sprung on a hostile
/// (its script run), spared by its own faction, disarmed and recovered,
/// one laid and sprung, the trap routines, a laid mine kept through a
/// snapshot; the sim alone.
#[test]
fn traps_lifecycle() {
    probed("traps", &sim::traps::probes(), 20);
}

/// Disarming a mine in one choice (owner's playtest, 2026-10-30: "fiddly
/// and sometimes leads to you detonating it"): on the proving ground the
/// player chooses Disarm on a K1 mine (its 1.5 m octagon, hostile) straight
/// on, at an angle, from the side, already running and from beside it;
/// walked there, it stops outside the mine's circle, never sets it off,
/// and disarms it. The sim alone. [approved on 2026-11-16's approval]
#[test]
fn mine_walk() {
    probed("mine walk", &sim::traps::walk_probes(), 5);
}

/// Stealth and Awareness (`docs/COMBAT.md`),
/// owner 2026-10-04: item skill bonuses worn, the spot and listen scores
/// at fixed rolls, stealth turned on and refused, ended by attacking,
/// unseen and seen on the proving ground at KOTOR's cadence, the sneak
/// opener, stealth XP; the sim alone.
#[test]
fn stealth_spot() {
    probed("stealth", &sim::stealth::probes(), 20);
}

/// A beast's attack (docs/COMBAT.md, "Beasts"): on the proving ground a
/// creature whose model has no humanoid swing, its script setting it on a
/// dummy, lands blows of its creature weapon at its attack's hit moment, a
/// round apart; its rounds run (`ScriptEndRound`) and the dummy hears it was
/// attacked (`ScriptAttacked`); a humanoid with empty hands punches with
/// its fists instead; set on a dummy of its own faction its attack lands
/// all the same; two runs end the same. The sim alone.
#[test]
fn beast_strikes() {
    probed("strike", &sim::strikes::probes(), 8);
}

/// A fight through a hold (docs/EVENTS.md, "End of round"): on the proving
/// ground a creature its script sets on a dummy, its rounds attacking again
/// as KOTOR's AI's do, is held for 30 s with the dummy in its reach; its
/// rounds run on through the hold and it lands blows again once the hold
/// is over (the Endar Spire's two Jedi, their scene holding them apart,
/// once stood idle for good); a creature its script sets on a dummy behind
/// the shut door keeps it as its target every step, unseen, past four
/// rounds (KOTOR's attack walks to its target until it reaches it); two
/// runs end the same. The sim alone.
#[test]
fn fight_through_a_hold() {
    probed("hold", &sim::strikes::hold_probes(), 3);
}

/// Fists (docs/COMBAT.md, "Fists"): on the proving ground a player with
/// empty hands, holding attack, punches a bare-handed foe to death, the
/// left and right punches in turn a round apart, each blow halfway through
/// its punch; the foe closes in and punches the player back, its punches in
/// the snapshot; two runs end the same. The sim alone.
#[test]
fn fists_brawl() {
    probed("fists", &sim::strikes::fist_probes(), 7);
}

/// Baton swings (proposed 2026-11-18): on the proving ground a player
/// holding a stun baton, attack held, swings KOTOR's two baton swings in
/// turn, each starting its interval after the last and hitting at the
/// swing's own hit moment, each hit paced by that interval so a round deals
/// one round's damage; no punch shows on the torso; a foe with a baton
/// closes in and swings back the same way; two runs end the same. The sim
/// alone.
#[test]
fn baton_swings() {
    probed("baton", &sim::strikes::baton_probes(), 7);
}

/// The player's blows on a creature that is not its foe (issue #341): on
/// the proving ground the player, bare-handed, holds attack at a neutral
/// creature for 12 s. Its punches meet the creature, which loses no hit
/// points, is never in combat and never runs its end-of-round script. A
/// foe struck the same way is in combat and its end-of-round script runs.
/// The sim alone. (proposed and approved 2026-11-12)
#[test]
fn blows_on_a_bystander() {
    probed("bystander", &sim::strikes::bystander_probes(), 3);
}

/// Weapons out and away (docs/COMBAT.md, "Weapons out and away"): on the
/// proving ground a saber a click lit (its draw flourish played) goes out
/// 8 s after the click (its put-away played); the
/// holster key puts it out at once, though its 8 s still run, and mid-swing
/// as the swing ends; an attack lights it again; a weapon taken out is out;
/// a saber a script holds lit stays lit; a foe's saber is lit as it closes
/// in; a gun away is raised before it fires; the action reads back; two runs end the same. The sim alone.
/// (approved 2026-10-11)
#[test]
fn holster_weapon() {
    probed("sheath", &sim::strikes::sheath_probes(), 12);
}

/// A pistol in each hand (KOTOR's two pistols, `combat::pair`): the guns
/// take turns, right then left, each from its own muzzle with its own
/// two-weapon penalty; the hand keys take neither down; a trigger let go
/// banks no shot; a pair broken mid-fight fires its one gun from the right;
/// Rapid Shot alternates (right, left, right, left; Multi Shot a shot more),
/// Power Blast fires both guns at once for one cost (owner's ask,
/// 2026-11-02), a steadied Sniper Shot fires both guns on the same step for
/// one cost (changed 2026-11-17, awaiting approval), and a gunner without
/// the feats only fires plain shots with [Feat attack]; a hostile creature with a pair fires
/// both, oftener than with one; the pair's state comes back whole from a
/// snapshot mid-burst; two runs end the same. The sim alone.
/// (approved 2026-10-25)
#[test]
fn dual_pistols() {
    probed("dual pistols", &sim::pair_probes::probes(), 18);
}

/// Hold to aim (`sim::aim_probes`). A player's shots go where the middle of
/// the screen looks, whatever the camera. Holding [Aim] raises the gun
/// fully after `weapons.aim.in_ms`, and letting go lowers it fully after
/// `weapons.aim.out_ms`. The aim and a Sniper Shot's steadying come back
/// whole from a snapshot. A snapshot from before hold to aim reads the gun
/// lowered. Putting the gun away lowers it. The scripted words `alt` and
/// `feat`, and `Command::other_mode`, hold the aim and feat attack buttons.
/// On the proving ground, a repeating blaster fully raised spreads its
/// shots by the aiming stance of `weapons.bloom.stance`, standing and
/// walking, and one still rising uses the normal spread. A character aiming covers
/// the distance a held [Walk] covers, also under Force Speed, and never
/// jumps or rolls. All seven blasters aim. A lightsaber, a vibroblade and
/// bare hands do not. A creature's held aim does nothing. A weapon switch,
/// the holster, a stun, a knockdown and a medpac each lower the gun on
/// the next step. A predicted step raises the gun as the authority's does.
/// With a blaster, [Feat attack] fires the feat attack, [Attack] counts as
/// not held while it is, and [Alt attack] does nothing. A Sniper Shot held
/// for `feats.specials.sniper_shot.steady_ms` fires one shot on the
/// release, with no spread, for one cost. Let go sooner, it fires nothing
/// and costs nothing. It may steady while the gun cools down after a shot.
/// Let go once steady, it leaves on the first step the gun is ready, so a
/// rifle's chained Sniper Shots leave one refire apart. While it steadies,
/// the character walks and cannot jump. A weapon switch, the holster, a
/// stun, a knockdown and a medpac each end it, also while a steady shot
/// waits for the gun, and nothing fires or is paid. A steady shot that
/// waits stays steady when the gun leaves the aimed state. [Next feat
/// attack] ends a steadying, a waiting shot or a Power Blast's charge, and
/// nothing fires from it or is paid twice. Without the stamina,
/// [Feat attack] fires as [Attack] does. A creature's mind fires Sniper
/// Shots without aiming. That creature carries no items (changed
/// 2026-11-19, awaiting approval). A feat attack chosen from the action bar is
/// the one [Feat attack] fires. [Feat attack] counts as an attack
/// everywhere an attack matters: a companion holding it fires nothing while
/// a conversation holds the world, and it ends stealth mode, breaks off a
/// revive and a steered walk, is an attack to the scripts, and cannot raise
/// a holstered gun while a grenade is readied.
/// The sim alone. (proposed 2026-11-17, awaiting approval)
#[test]
fn aim() {
    probed("aim", &sim::aim_probes::probes(), 40);
}

/// Every pistol is held in one hand, by its `baseitems.2da` row's
/// `weaponwield` (#338). The blaster pistol, the heavy and hold-out
/// blasters, and the ion, disruptor and sonic pistols take JA's pistol
/// ready pose and shot. The rifles, the bowcaster and the repeaters take
/// the rifle's. An ion blaster beside a blaster pistol pairs as two pistols.
/// The cells are the games' own (K1 and TSL share them). The sim alone.
/// (proposed and approved 2026-11-12)
#[test]
fn pistols_in_one_hand() {
    use sim::combat::Delivery;
    use sim::combat::saber::{Held, Kit};
    use sim::combat::sheet::{Sheet, Weapon, build};
    use sim::motion::{Anim, gun_ready, gun_shot};
    // Each base item row and its `weaponwield` and `weaponsize`.
    let gun = |(row, wield, size): (u16, i64, i64)| Weapon {
        base_item: row,
        delivery: Delivery::of_base_item(row).expect("a gun's row"),
        build: build::of(Some(wield), Some(size)),
        ..Weapon::UNARMED
    };
    let pistols = [12, 13, 14, 15, 16, 17].map(|row| (row, 4, 2));
    let long_guns = [18, 19, 20, 21, 22, 77]
        .map(|row| (row, 5, 4))
        .into_iter()
        .chain([(23, 6, 4), (24, 6, 4)]);
    let cases = pistols
        .into_iter()
        .map(|row| (row, true))
        .chain(long_guns.map(|row| (row, false)));
    for (cells, one_handed) in cases {
        let mut sheet = Sheet::dev_soldier();
        sheet.weapons = [Some(gun(cells)), None];
        let row = cells.0;
        let Held::Blaster(held) = Kit::of(&sheet).held(0) else {
            panic!("baseitems.2da row {row} is not held as a gun");
        };
        assert_eq!(held.one_handed, one_handed, "baseitems.2da row {row}");
        let (ready, shot) = if one_handed {
            (Anim::TORSO_WEAPONREADY2, Anim::BOTH_ATTACK2)
        } else {
            (Anim::TORSO_WEAPONREADY3, Anim::BOTH_ATTACK3)
        };
        assert_eq!(gun_ready(held.one_handed), ready, "row {row}'s ready pose");
        assert_eq!(gun_shot(held.one_handed), shot, "row {row}'s shot");
    }
    // An ion blaster in the right hand and a blaster pistol in the left.
    let (ion, pistol) = (gun((15, 4, 2)), gun((12, 4, 2)));
    assert!(sim::inventory::pairs(&ion, &pistol), "the two pistols pair");
    let mut sheet = Sheet::dev_soldier();
    sheet.weapons = [Some(ion), Some(pistol)];
    assert_eq!(sheet.wield_number(), 6, "two pistols' wield number");
    let kit = Kit::of(&sheet);
    for hand in 0..2 {
        assert!(
            matches!(kit.held(hand), Held::Blaster(gun) if gun.one_handed),
            "hand {hand} holds its pistol in one hand"
        );
    }
}

/// A feat attack chosen with the next-feat key (`combat::picks`): a gun
/// goes round the lines known, each type keeping its own; two blades and a
/// double-bladed weapon carry each melee line known in turn, then none, and
/// a blow carries the chosen feat (Flurry makes two blades, a staff or
/// fists attack faster, and multiplies no blow's damage); a single
/// blade keeps no feat choice, and Flurry, Critical Strike or Power Attack
/// chosen on the action bar switches it to the fast, medium or strong
/// style; a script's talent chooses too; the choices come
/// back from their bytes. The sim alone. [approved on 2026-11-16's approval]
#[test]
fn feat_picks() {
    probed("feat picks", &sim::picks_probes::probes(), 8);
}

/// The action bar on the sheet (`combat::bar`). A content put in a slot
/// moves there, and swaps places with what the slot held if it was already
/// on the bar. A slot past the bar's end is refused, and clearing a slot
/// empties it. The bar comes back whole from its bytes, and a sheet from a
/// snapshot older than the bar reads an empty bar. A bar from a snapshot
/// older than the ten slots reads its six slots, and slots 7 to 10 are
/// empty. The HUD shows the first six slots, and the slots after them up to
/// the last one that holds something. The bar's first fill
/// puts attack powers, the feat attacks the weapon in hand chooses among,
/// grenades and medpacs in the first four slots. A single blade chooses
/// among none, so its first fill puts no feat attack on the bar. A power learned later takes an
/// empty slot or the slot of its lower tier. The host fills the bar, and a
/// client leaves it to the host. The power wheel lists offensive powers
/// first. It leaves out what the player hid, lower tiers, and what is on
/// the bar, except an item kind of which the character carries two or more
/// different items. Mines are listed only with a rank in Demolitions. Choosing a feat
/// attack sets it for the weapon in hand. For two blades, a double-bladed
/// weapon and empty hands, choosing it again turns it off. A single blade
/// keeps no feat choice. A gun always uses a line the character
/// knows, so choosing the line a gun uses already changes nothing. The bar
/// edit and feat attack actions come back whole from their
/// bytes. A seat edits only the bars of the party members it may control,
/// and puts on them only what the character may put there: no power it
/// does not know, and mines only when the party carries a kit. The sim
/// alone. [approved on 2026-11-16]
#[test]
fn action_bar_state() {
    probed("action bar", &sim::combat::bar_probes::probes(), 24);
}

/// The Force powers and feat attacks that the action bar and the power
/// wheel offer (issue 417). Every power that a menu of the game offers is
/// among them, including a power for the caster's own side picked at a
/// level-up and a power past row 255. The force button casts each of them
/// through its impact script. A power that no menu offers is left out.
/// With fists or a stun baton, the character chooses among the melee feat
/// attack lines, and each blow uses the line chosen. The sim alone.
/// [approved on 2026-11-16]
#[test]
fn power_and_feat_cycle() {
    probed(
        "power and feat cycle",
        &sim::power_cycle_probes::probes(),
        4,
    );
}

/// Armour barring Force powers (issue 428), as both games' executables
/// decide it when a cast begins from each `spells.2da` row's
/// `forbiditemmask` and `requireitemmask`: the power key with a barred
/// power selected casts and pays nothing, a queued cast of it (a script's,
/// an AI talent's) ends, and both run without the armour; an item in any
/// slot reaches the mask; a required item allows its power. The sim alone
/// (approved 2026-11-16).
#[test]
fn armour_bars_powers() {
    probed("armour bars powers", &sim::armour_force_probes::probes(), 4);
}

/// The duel rules (`kjk sim probes --only "duel rules"`): duels played from
/// trace scenarios under the JA, Movie Duels, Movie Duels Advanced and
/// Advanced rules. Blocks, Stamina, kicks, the companion the player leads
/// and the other rules each have their checks. The sim alone (proposed
/// 2026-11-17, awaiting approval).
#[test]
fn duel_rules() {
    probed("duel rules", &sim::trace::duel_probes::probes(), 71);
}

/// TSL's Force rules (`kjk sim probes --only "tsl force"`): the Forms, a
/// power's cost by alignment and the room's Force rating, Force point
/// regeneration, and the powers each class is granted. Five checks of the
/// Force rebalance's powers join them: single lightning and drain strikes,
/// one charge for a scripted grip, the ranges, Speed's damage and a scripted
/// Force Armor. The sim alone (proposed 2026-11-17, awaiting approval; the
/// rebalance's checks proposed 2026-11-29).
#[test]
fn tsl_force() {
    probed("tsl force", &sim::force_probes::probes(), 24);
}

/// Force Scream's ear covering (`kjk sim probes --only "force scream"`): a
/// foe that fails its save covers its ears for the rulebook's time and plays
/// JA's clips for it, one that makes the save does not, a droid never does,
/// the native save covers them too, and a second scream inside the immunity
/// does not cover them again. The sim alone (proposed 2026-11-17, awaiting
/// approval).
#[test]
fn force_scream_ears() {
    probed("force scream", &sim::scream_probes::probes(), 5);
}

/// C11's holds (`kjk sim probes --only holds`): a stun, stasis, fear, sleep
/// or droid stun lasts its own time up to the Longest Hold, its target rolls
/// the save that first allowed it each round with a growing bonus, repeated
/// holds are shorter and a fourth is refused with "Immune", story holds keep
/// the old round, an old snapshot's hold rolls nothing, and the design's two
/// examples go their full length about 37% and 2% of the time. The sim
/// alone (proposed 2026-11-19, awaiting approval).
#[test]
fn crowd_holds() {
    probed("holds", &sim::hold_probes::probes(), 22);
}

/// The powers only their impact scripts cast (`kjk sim probes --only
/// "power rows"`): a scripted power from a foe's menu reaches as far as its
/// row's range and its script's own sphere decides whom it reaches, its
/// cast shows the row's clips, a creature casts one its script chose and
/// the native chooser picks one by its row; a sheet that knows power and
/// feat row 400 survives a snapshot, an old one loads; the Force routines
/// mods call are bound, and a call of an unbound routine warns once
/// (awaiting the owner's approval).
#[test]
fn power_rows() {
    probed("power rows", &sim::power_rows_probes::probes(), 8);
}

/// The talents a companion's combat script queues (`kjk sim probes --only
/// "companion talents"`). A companion's own AI drops every Force power it
/// queues as a talent, whether the script named the power or found it. A
/// power the script casts with `ActionCastSpellAtObject` is still cast. A
/// companion keeps a medpac and a droid's own weapon. A feat becomes an
/// attack on the feat's target, because the engine chooses the companion's
/// feat line (changed 2026-11-20, awaiting approval). It keeps a talent
/// that another script queues for it. A droid drops its shield. An enemy
/// keeps every talent.
#[test]
fn companion_talents() {
    probed(
        "companion talents",
        &sim::companion_talent_probes::probes(),
        10,
    );
}

/// The talents an enemy's combat scripts queue (`kjk sim probes --only
/// "enemy talents"`). A Force power and a medpac that an enemy's generic
/// combat script queues are dropped, because the engine chooses them. A
/// feat from the same script becomes an attack on the feat's target,
/// because the engine chooses the enemy's feat line (changed 2026-11-20).
/// A feat the same script uses at a location becomes an attack on the
/// enemy's own target. A creature its scripts set to attack with its weapon
/// only keeps the feat. A gunner fires no feat special while a power talent
/// of its script holds, and fires one when none does (added 2026-11-21).
/// A droid's own weapon from the same script is kept. A power or a feat
/// from a script outside the list of generic combat scripts is kept, and
/// so is a power from a script that is not the enemy's AI hook. A power
/// from each boss script that the survey of 19 November 2026 found is
/// kept. (proposed 2026-11-19, awaiting approval)
#[test]
fn enemy_talents() {
    probed(
        "enemy talents",
        &sim::companion_talent_probes::enemy_probes(),
        14,
    );
}

/// The Force powers and grenades a companion chooses itself (`kjk sim
/// probes --only "companion choices"`). A companion heals a hurt ally. It
/// throws a grenade only at a group of enemies, and never one of the
/// party's last two grenades. It waits between uses. It leaves medpacs to
/// its own script and uses no stim. Two companions together never spend
/// the party's last two grenades. A companion chooses nothing while a
/// conversation holds the world, or while the player leads it. A feat
/// that its script picks every round does not stop it from healing. It
/// casts Revitalize only when a member of the party has fallen. It fires
/// no rocket without a wrist launcher. It casts Energy Resistance against a
/// blaster, only the highest rank it knows, and no buff against a
/// vibroblade. It casts Force Barrier against
/// a vibroblade. It does not cast a buff whose effect already runs on it.
#[test]
fn companion_choices() {
    probed("companion choices", &sim::choice_probes::probes(), 22);
}

/// The Force powers, items and grenades an enemy chooses itself (`kjk sim
/// probes --only "enemy choices"`). An enemy casts a disabling power on a
/// target that is not disabled. It throws a grenade from its own pack at
/// two members of the party standing together, and the party keeps all of
/// its own grenades. It throws its last grenade. It raises its own energy
/// shield against a player with a blaster. Below half health it uses the
/// weakest medpac that restores all its missing hit points, or a stronger
/// one when the weakest would not. A neutral creature beside the fight uses
/// nothing. An enemy uses no medpac when a script ends its fight on the
/// step on which it chose one. An enemy its scripts set to attack with its
/// weapon only casts nothing. (proposed 2026-11-19, awaiting approval)
#[test]
fn enemy_choices() {
    probed("enemy choices", &sim::enemy_choice_probes::probes(), 9);
}

/// The waits that the characters of one side keep for each other
/// (`sim::combat::choose::side_allows`, `ai.choices.side_wait_ms`). A
/// character may use a grenade, an area power, a disable, a heal or a buff
/// only when no ally it can see used the same kind within that kind's
/// wait. Each kind is refused 1 ms before its wait ends, and allowed when
/// it ends and when no ally used it. Four enemies with grenades facing two
/// members of the party standing together throw at least twice in 30
/// seconds, and never twice within the grenade's wait. Two companions who
/// know Heal, beside a badly hurt player, heal at least twice in 30
/// seconds, and never twice within the heal's wait. (proposed 2026-11-19,
/// awaiting approval)
#[test]
fn choice_side_waits() {
    use sim::combat::choose::{SideKind, side_allows, side_wait_ms};
    let used = 1_000;
    for &kind in SideKind::ALL {
        let ends = used + side_wait_ms(kind);
        for (now, last, expected) in [
            (ends - 1, Some(used), false),
            (ends, Some(used), true),
            (used, None, true),
        ] {
            assert_eq!(
                side_allows(kind, now, last),
                expected,
                "{kind:?} at {now} ms after an ally's use at {last:?}"
            );
        }
    }
    use sim::combat::choose::{Choice, side_kind};
    use sim::combat::spells::{
        FORCE_POWER_FORCE_VALOR, FORCE_POWER_SPEED_BURST, ITEM_ABILITY_ENERGY_SHIELD,
    };
    assert_eq!(
        side_kind(Choice::Power(FORCE_POWER_FORCE_VALOR)),
        Some(SideKind::Buff)
    );
    assert_eq!(side_kind(Choice::Power(FORCE_POWER_SPEED_BURST)), None);
    assert_eq!(side_kind(Choice::Item(ITEM_ABILITY_ENERGY_SHIELD)), None);
    probed(
        "enemy side waits",
        &sim::enemy_choice_probes::side_wait_probes(),
        1,
    );
    probed(
        "companion side waits",
        &sim::choice_probes::side_wait_probes(),
        1,
    );
}

/// Powers the combat AI leaves out because they would do nothing
/// (`sim::combat::choose::does_something`). Each row is one case. Force
/// Scream does nothing to a target that cannot be made to cover its ears.
/// Force Suppression does nothing to a target whose weakest running power
/// is too strong for it. Neither dispel does anything to a target with no
/// power running. Beast Trick and Beast Confusion do nothing to a target
/// that is not a beast. The AI also leaves out Rage below half health
/// (`wise_for`), and a lower rank of a line whose higher rank the
/// character knows (`outranked`).
#[test]
fn choice_effects() {
    use sim::combat::choose::{Mark, does_something};
    use sim::combat::spells::{
        FORCE_POWER_BEAST_CONFUSION, FORCE_POWER_BEAST_TRICK, FORCE_POWER_FORCE_BREACH,
        FORCE_POWER_FORCE_SCREAM, FORCE_POWER_STUN, FORCE_POWER_SUPRESS_FORCE,
    };
    let deaf = Mark {
        deaf: true,
        ..Mark::default()
    };
    let buffed = |level: u8| Mark {
        buff: Some(level),
        ..Mark::default()
    };
    let beast = Mark {
        beast: true,
        ..Mark::default()
    };
    let rows = [
        (
            "scream on a hearing target",
            FORCE_POWER_FORCE_SCREAM,
            Mark::default(),
            true,
        ),
        (
            "scream on a deaf target",
            FORCE_POWER_FORCE_SCREAM,
            deaf,
            false,
        ),
        ("stun on a deaf target", FORCE_POWER_STUN, deaf, true),
        (
            "suppression on a level 2 power",
            FORCE_POWER_SUPRESS_FORCE,
            buffed(2),
            true,
        ),
        (
            "suppression on a level 3 power",
            FORCE_POWER_SUPRESS_FORCE,
            buffed(3),
            false,
        ),
        (
            "suppression on no power",
            FORCE_POWER_SUPRESS_FORCE,
            Mark::default(),
            false,
        ),
        (
            "breach on a level 3 power",
            FORCE_POWER_FORCE_BREACH,
            buffed(3),
            true,
        ),
        (
            "breach on no power",
            FORCE_POWER_FORCE_BREACH,
            Mark::default(),
            false,
        ),
        (
            "beast trick on a beast",
            FORCE_POWER_BEAST_TRICK,
            beast,
            true,
        ),
        (
            "beast trick on a person",
            FORCE_POWER_BEAST_TRICK,
            Mark::default(),
            false,
        ),
        (
            "beast confusion on a person",
            FORCE_POWER_BEAST_CONFUSION,
            Mark::default(),
            false,
        ),
        ("stun on a beast", FORCE_POWER_STUN, beast, true),
    ];
    for (what, row, mark, wanted) in rows {
        assert_eq!(does_something(row, mark), wanted, "{what}");
    }
    // Rage is wise only at `ai.choices.rage_above` of the maximum hit
    // points or more. Other powers are wise at any health.
    use sim::combat::choose::wise_for;
    use sim::combat::spells::{FORCE_POWER_FURY, FORCE_POWER_HEAL};
    let limit = rules::ai::choices::RAGE_ABOVE;
    let wise = [
        ("rage at the limit", FORCE_POWER_FURY, limit, true),
        (
            "rage below the limit",
            FORCE_POWER_FURY,
            limit - 0.01,
            false,
        ),
        ("heal below the limit", FORCE_POWER_HEAL, limit - 0.01, true),
    ];
    for (what, row, health, wanted) in wise {
        let none = sim::combat::force::Shapes::none();
        assert_eq!(wise_for(row, health, none), wanted, "{what}");
    }
    // A rank is outranked when the character knows a rank that lists it
    // as a prerequisite in `spells.2da`. Force Barrier (135) is needed by
    // Improved Force Barrier (136), which Master Force Barrier (137) needs.
    use sim::combat::choose::outranked;
    use sim::combat::spells::{
        FORCE_POWER_FORCE_BARRIER, FORCE_POWER_IMPROVED_FORCE_BARRIER,
        FORCE_POWER_MASTER_FORCE_BARRIER,
    };
    let (barrier, improved, master) = (
        FORCE_POWER_FORCE_BARRIER,
        FORCE_POWER_IMPROVED_FORCE_BARRIER,
        FORCE_POWER_MASTER_FORCE_BARRIER,
    );
    // Master Energy Resistance (133) needs Resist Energy 2 (40) and Resist
    // Energy 1 (42). The first-party shapes order only Resist Energy 1 and
    // 2. Mass Stasis (44) needs Stun (46) and Stasis (29), and the
    // first-party shapes put all three on one line of the same level.
    let none = sim::combat::force::Shapes::none();
    use sim::combat::spells::{
        FORCE_POWER_MASS_STASIS, FORCE_POWER_MASTER_ENERGY_RESISTANCE, FORCE_POWER_RESIST_ENERGY_1,
        FORCE_POWER_RESIST_ENERGY_2, FORCE_POWER_STASIS,
    };
    let (energy_1, energy_2, energy_master) = (
        FORCE_POWER_RESIST_ENERGY_1,
        FORCE_POWER_RESIST_ENERGY_2,
        FORCE_POWER_MASTER_ENERGY_RESISTANCE,
    );
    let (stasis, mass_stasis) = (FORCE_POWER_STASIS, FORCE_POWER_MASS_STASIS);
    let needs = std::collections::BTreeMap::from([
        (improved, [Some(barrier), None]),
        (master, [Some(improved), None]),
        (energy_2, [Some(energy_1), None]),
        (energy_master, [Some(energy_2), Some(energy_1)]),
        (stasis, [Some(FORCE_POWER_STUN), None]),
        (mass_stasis, [Some(FORCE_POWER_STUN), Some(stasis)]),
    ]);
    let all_energy = [energy_1, energy_2, energy_master];
    let ranks = [
        (
            "the first rank, the second known",
            barrier,
            &[barrier, improved][..],
            true,
        ),
        (
            "the second rank, the third not known",
            improved,
            &[barrier, improved][..],
            false,
        ),
        (
            "the second rank, the third known",
            improved,
            &[barrier, improved, master][..],
            true,
        ),
        (
            "the highest rank",
            master,
            &[barrier, improved, master][..],
            false,
        ),
        ("the only rank known", barrier, &[barrier][..], false),
        (
            "resist energy 2, master energy resistance known",
            energy_2,
            &all_energy[..],
            true,
        ),
        (
            "resist energy 1, master energy resistance known",
            energy_1,
            &all_energy[..],
            true,
        ),
        (
            "master energy resistance",
            energy_master,
            &all_energy[..],
            false,
        ),
        (
            "stasis, mass stasis known on the same line",
            stasis,
            &[FORCE_POWER_STUN, stasis, mass_stasis][..],
            false,
        ),
    ];
    for (what, row, known, wanted) in ranks {
        assert_eq!(
            outranked(row, |r| known.contains(&r), &needs, none),
            wanted,
            "{what}"
        );
    }
    // The chooser offers only the highest rank a character knows of each
    // line (`highest_known`). A character who knows all three energy
    // resistance powers is offered only Master Energy Resistance. Stun,
    // Stasis and Mass Stasis are one level of one mapped line, so all three
    // are offered, as before.
    use sim::combat::choose::highest_known;
    let knowing = |rows: &[u16]| {
        rows.iter()
            .fold(sim::combat::sheet::Powers::default(), |powers, row| {
                powers.with(*row)
            })
    };
    let stuns = [FORCE_POWER_STUN, stasis, mass_stasis];
    let highest = [
        ("resist energy 1 of three", energy_1, &all_energy[..], false),
        ("resist energy 2 of three", energy_2, &all_energy[..], false),
        (
            "master energy resistance",
            energy_master,
            &all_energy[..],
            true,
        ),
        (
            "resist energy 2 without the master rank",
            energy_2,
            &[energy_1, energy_2][..],
            true,
        ),
        (
            "resist energy 1 under resist energy 2",
            energy_1,
            &[energy_1, energy_2][..],
            false,
        ),
        ("stasis among the stun line", stasis, &stuns[..], true),
        (
            "barrier under improved barrier",
            barrier,
            &[barrier, improved][..],
            false,
        ),
    ];
    for (what, row, known, wanted) in highest {
        assert_eq!(
            highest_known(row, &knowing(known), Some(&needs), none),
            wanted,
            "{what}"
        );
    }
    // An effect of power `spell` shows that power `row` runs when `spell`
    // is `row` or a higher rank of its line. Inspire Followers IV (170)
    // needs III (169), which needs I (167). Without prerequisites, only the
    // same row counts.
    use sim::combat::choose::covers;
    let inspire = std::collections::BTreeMap::from([
        (168, [Some(167), None]),
        (169, [Some(167), Some(168)]),
        (170, [Some(169), None]),
    ]);
    let lines = [
        ("the same rank", barrier, barrier, Some(&needs), true),
        ("a higher rank", master, barrier, Some(&needs), true),
        ("a lower rank", barrier, master, Some(&needs), false),
        ("another line", energy_master, barrier, Some(&needs), false),
        ("two ranks up the line", 170, 167, Some(&inspire), true),
        (
            "no prerequisites, a higher rank",
            master,
            barrier,
            None,
            false,
        ),
        (
            "no prerequisites, the same rank",
            barrier,
            barrier,
            None,
            true,
        ),
    ];
    for (what, spell, row, prerequisites, wanted) in lines {
        assert_eq!(covers(spell, row, prerequisites), wanted, "{what}");
    }
}

/// The reasons a buff fits the fight (`ai.choices.reasons`,
/// `sim::combat::choose::fits`). No row has two reasons, every listed row
/// is a buff, and every buff that no reason lists is always fit. Each row
/// of the second table is one reason, true and false.
#[test]
fn choice_reasons() {
    use sim::combat::choose::{Choice, Foes, ROWS_BY_REASON, Reason, Scene, fits, reason_of};
    let buffs = rules::ai::choices::kinds::BUFF;
    let mut seen = std::collections::BTreeMap::new();
    for (reason, rows) in ROWS_BY_REASON {
        for &row in rows {
            assert!(
                buffs.contains(&row),
                "{reason:?} lists row {row}, which is not a buff"
            );
            if let Some(other) = seen.insert(row, reason) {
                panic!("row {row} is both {other:?} and {reason:?}");
            }
            assert_eq!(reason_of(Choice::Power(row)), reason);
        }
    }
    for row in buffs.iter().filter(|row| !seen.contains_key(row)) {
        assert_eq!(reason_of(Choice::Power(*row)), Reason::Always, "row {row}");
    }
    let calm = Scene {
        now: 1000,
        fight_ms: 1000,
        intense: false,
        companion: true,
        own_health: 1.0,
        lowest_ally_health: 1.0,
        own_droid: false,
        own_blade: false,
        foes: Foes::default(),
        intense_buff: false,
        target: None,
    };
    let facing = |foes: Foes| Scene { foes, ..calm };
    let energy = Foes {
        energy: true,
        ..Foes::default()
    };
    let physical = Foes {
        physical: true,
        ..Foes::default()
    };
    let force = Foes {
        force: true,
        ..Foes::default()
    };
    let rows = [
        (Reason::Energy, facing(energy), true),
        (Reason::Energy, facing(physical), false),
        (Reason::Physical, facing(physical), true),
        (Reason::Physical, facing(force), false),
        (Reason::ForceUsers, facing(force), true),
        (Reason::ForceUsers, facing(energy), false),
        (
            Reason::Intense,
            Scene {
                intense: true,
                ..calm
            },
            true,
        ),
        (Reason::Intense, calm, false),
        (
            Reason::Blade,
            Scene {
                own_blade: true,
                ..calm
            },
            true,
        ),
        (Reason::Blade, calm, false),
        (Reason::Always, calm, true),
    ];
    for (reason, scene, wanted) in rows {
        assert_eq!(fits(reason, &scene), wanted, "{reason:?} in {scene:?}");
    }
}

/// The grenades a character has used or is about to throw that the party's
/// inventory still counts (`sim::combat::items::Pack::not_yet_taken`). A
/// companion subtracts its own and every other member's from what the
/// inventory shows. The companion keeps the party's last grenades only
/// when this count is right. Each row is one state of the pack. The rows
/// are nothing pending, a throw queued, a throw charging, a use not yet
/// taken, and a use of another row.
#[test]
fn grenades_not_yet_taken() {
    use sim::combat::Sheet;
    use sim::combat::items::Pack;
    const FRAG: u16 = 87;
    const THERMAL: u16 = 89;
    let sheet = Sheet::dev_soldier();
    let at = |row: u16| {
        sheet
            .items
            .iter()
            .position(|carried| carried.is_some_and(|carried| carried.row == row))
            .expect("the dev soldier carries the row")
    };
    let used = |row: u16| {
        let mut pack = Pack::default();
        pack.used[at(row)] = 1;
        pack
    };
    let rows = [
        ("nothing pending", Pack::default(), 0),
        (
            "a frag queued",
            Pack {
                queued: Some(FRAG),
                ..Pack::default()
            },
            1,
        ),
        (
            "a frag charging",
            Pack {
                charging_from: Some(1000),
                ..Pack::default()
            },
            1,
        ),
        ("a frag used, not yet taken", used(FRAG), 1),
        ("a thermal used", used(THERMAL), 0),
    ];
    for (what, pack, wanted) in rows {
        assert_eq!(pack.not_yet_taken(&sheet, FRAG, 2000), wanted, "{what}");
    }
}

/// A queued grenade row that cannot be thrown is forgotten
/// (`sim::combat::grenades::pull`), so that it never counts as a coming
/// throw forever. Each row is one pack. A rocket queued by a character
/// without a wrist launcher is forgotten. A frag queued by a character with
/// no frag left is forgotten. A frag queued by a character who carries one
/// stays queued, and so does a rocket queued by a character wearing a
/// launcher.
#[test]
fn unthrowable_grenades_forgotten() {
    use sim::combat::grenades::{pull, usable};
    use sim::combat::items::{Carried, Pack};
    const FRAG: u16 = 87;
    const ROCKET: u16 = 185;
    let carried = |row: u16| Carried { row, count: 1 };
    let items = [Some(carried(FRAG)), Some(carried(ROCKET)), None, None, None];
    let only_rockets = [Some(carried(ROCKET)), None, None, None, None];
    let rows = [
        ("a rocket, no launcher", ROCKET, items, false, None),
        ("a frag, none carried", FRAG, only_rockets, true, None),
        ("a frag, one carried", FRAG, items, false, Some(FRAG)),
        (
            "a rocket, a launcher worn",
            ROCKET,
            items,
            true,
            Some(ROCKET),
        ),
    ];
    for (what, row, items, launcher, wanted) in rows {
        let mut pack = Pack {
            queued: Some(row),
            ..Pack::default()
        };
        let throwable = usable(&items, launcher);
        let thrown = pull(&mut pack, (&throwable, None), 0, false, 1000);
        assert!(
            thrown.is_none(),
            "{what}: nothing is thrown without a press"
        );
        assert_eq!(pack.queued, wanted, "{what}");
    }
}

/// The chooser's order of preference (`sim::combat::choose::ranked`). Its
/// first entry is what `choose` picks. A passing heal comes first, and the
/// rest go from the highest score down. An option that does not pass is
/// never in the list.
#[test]
fn choice_ranks() {
    use sim::combat::choose::{Choice, Kind, Option_, Scene, Target, choose, ranked};
    let option = |choice, kind| Option_ {
        choice,
        kind,
        droids_only: false,
        running: false,
        heals_caster: false,
    };
    let target = Target {
        in_reach: false,
        disabled: true,
        staggered: false,
        droid: false,
        hostiles_near: 3,
        allies_near: 0,
    };
    let scene = Scene {
        now: 60_000,
        fight_ms: 60_000,
        intense: true,
        companion: true,
        own_health: 1.0,
        lowest_ally_health: 0.2,
        own_droid: false,
        own_blade: false,
        foes: sim::combat::choose::Foes::default(),
        intense_buff: false,
        target: Some(target),
    };
    let options = [
        option(Choice::Power(35), Kind::Damage),
        option(Choice::Grenade(87), Kind::AreaDamage),
        option(Choice::Power(46), Kind::Disable),
        option(Choice::Power(28), Kind::Heal),
    ];
    for pick in [0.0, 0.5, 0.99] {
        let order = ranked(&options, &scene, pick);
        assert_eq!(order.first().copied(), choose(&options, &scene, pick));
        assert_eq!(order[0], Choice::Power(28), "the heal comes first");
        assert_eq!(
            order.len(),
            3,
            "the disable on a disabled target is left out"
        );
        assert!(order.contains(&Choice::Power(35)) && order.contains(&Choice::Grenade(87)));
    }
}

/// A medpac used under steady hits (`kjk sim probes --only "medpac
/// hits"`). A hurt enemy and a hurt companion whose scripts are written as
/// `k_ai_master` is each heal once their medpac's use is over, though a hit
/// lands every half second. An enemy whose use begins late in a combat round
/// heals too, because its round ends only once the use is over. A story
/// script that clears the enemy's actions on every hit still breaks the use
/// off, and the enemy keeps its medpac (awaiting the owner's approval).
#[test]
fn medpac_hits() {
    probed("medpac hits", &sim::medpac_hit_probes::probes(), 4);
}

/// KOTOR 2's Force powers in KOTOR 1 (`kjk::probes::kotor2_powers`, `kjk
/// sim probes --only "kotor2 powers"`): the 23 rows KOTOR 1 gets with KOTOR
/// 2's costs, names, icons and levels, KOTOR 1's own data and rules unchanged, a
/// mod's row 132 with KOTOR 2's rows lent after it, and a KOTOR 1 Jedi casting
/// Force Barrier, Battle Meditation and Force Scream through KOTOR 2's
/// script. Needs `--features rig` and both installs.
/// (proposed 2026-11-17, awaiting approval)
#[test]
fn kotor2_powers_in_kotor1() {
    #[cfg(not(feature = "rig"))]
    println!("kotor2_powers_in_kotor1 skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("kotor2 powers", &kjk::probes::kotor2_powers(), 11);
}

/// KOTOR 2's feats in KOTOR 1 (`kjk::probes::kotor2_feats`, `kjk sim
/// probes --only "kotor2 feats"`): the 38 rows KOTOR 1 gets with KOTOR 2's
/// names, icons, picks and grants, the Class Skill feats by KOTOR 1's
/// skills, KOTOR 1's own rows unchanged, a mod's row 125 with KOTOR 2's
/// feats lent after it, missed grants caught up at the next level, and each new
/// feat rule with and without its feat, Dual Strike in a scene too. Needs
/// `--features rig` and both installs.
/// (proposed 2026-11-17, awaiting approval)
#[test]
fn kotor2_feats_in_kotor1() {
    #[cfg(not(feature = "rig"))]
    println!("kotor2_feats_in_kotor1 skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("kotor2 feats", &kjk::probes::kotor2_feats(), 18);
}

/// KOTOR 1 past level 20 (`kjk::probes::kotor1_level_50`, `kjk sim probes
/// --only "kotor1 level 50"`): every KOTOR 1 class's tables to level 50 with
/// KOTOR 1's own rows for levels 1 to 20 kept, each class levelled from 20
/// to 21 and from 20 to 30, Master Revitalize at level 21, and KOTOR 2's
/// tables unchanged. Needs `--features rig` and both installs.
/// (proposed 2026-11-17, awaiting approval)
#[test]
fn kotor1_level_50() {
    #[cfg(not(feature = "rig"))]
    println!("kotor1_level_50 skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("kotor1 level 50", &kjk::probes::kotor1_level_50(), 5);
}

/// Script-driven TSL feats (`kjk::probes::script_feats`, `kjk sim probes
/// --only "script feats"`): Force Chain, Evasion, and Spirit run through
/// KOTOR 2's own `k_sp1_generic` and `a_attonspirit` scripts. Needs
/// `--features rig` and a KOTOR 2 install.
#[test]
fn script_feats() {
    #[cfg(not(feature = "rig"))]
    println!("script_feats skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("script feats", &kjk::probes::script_feats(), 3);
}

/// Rows by label (`kjk::probes::rows_by_label`, `kjk sim probes --only "rows
/// by label"`): in the sim, a mod's script and a lent script each get their
/// own row numbers from the routines, a sheet keeps canonical numbers and
/// survives a snapshot; on both games' data, the identity without mods, a
/// made-up mod's named rows at the engine's numbers and its own rows past
/// KOTOR 2's, KOTOR 2's rows lent after the mod's skipping its labels,
/// prerequisites, a creature template and an item naming install rows, the
/// action bar's icon, the same map twice, lent scripts told apart, a feat of
/// a mod's own and a replaced `k_sp1_generic`. Needs `--features rig` and
/// both installs for the second part. (proposed 2026-11-17, awaiting approval)
#[test]
fn rows_by_label() {
    #[cfg(not(feature = "rig"))]
    println!("rows_by_label skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("rows by label", &kjk::probes::rows_by_label(), 15);
}

/// Real Force power mods (`kjk::probes::real_mods`, `kjk sim probes --only
/// "real mods"`) on game folders a patcher patched, named by
/// `KJK_MODDED_KOTOR2` (High-Level Force Powers 2.0 and 2.1, Powers of the
/// Triumvirate, or both) and `KJK_MODDED_KOTOR1` (K2 Force Powers for K1,
/// Bastila Has TSL Battle Meditation). Without either variable it is
/// skipped and says so; a check about a mod the folder lacks is left out and
/// says so. Needs `--features rig`. (proposed 2026-11-17, awaiting approval)
#[test]
fn real_mods() {
    #[cfg(not(feature = "rig"))]
    println!("real_mods skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    {
        let named = ["KJK_MODDED_KOTOR2", "KJK_MODDED_KOTOR1"]
            .into_iter()
            .filter(|var| std::env::var(var).is_ok_and(|path| !path.trim().is_empty()))
            .count();
        if named == 0 {
            println!(
                "real_mods skipped: KJK_MODDED_KOTOR2 and KJK_MODDED_KOTOR1 name no game folders"
            );
            return;
        }
        // A folder with any of the mods gives at least three checks (the
        // rows, the level-up and the creatures' menus); the checks of a
        // mod it lacks are left out and named on the standard error.
        probed("real mods", &kjk::probes::real_mods(), 3 * named);
    }
}

/// Force Bleed, the sample mod in `samples/mods/sith-bleed`
/// (`kjk::probes::sith_bleed`, `kjk sim probes --only "sith bleed"`): its
/// rows merged, its compiled script up to date, its menu, level-up and
/// level-up chart, its place on the power wheel and its icon, cast, damage
/// over time, save, status icon, an enemy's cast, a save and load and a
/// co-op client's copy of the bleeding target. Native mod hooks add the
/// lightsaber bonus, a second mock mod's damage hook runs beside it in both
/// load orders, the same scene with both hooks ends with the same hash
/// twice, and a test status hook and a test power hook change the target's
/// vitality by their exact amounts. An enemy who knows the power waits
/// until the target has stopped bleeding before it casts the power again.
/// With a test enemy tactic hook that bids for the power, the enemy recasts
/// it only when the bleed has at most 1 second left. A test enemy tactic
/// hook's bid is cast, and two bids of the same score follow the tie rule.
/// A test hook's bid for a heal while nobody is hurt is refused and not
/// cast. No check is marked as expected to fail (`samples/mods/sith-bleed/GAPS.md`),
/// and a check that cannot reach its assertion fails. Without a KOTOR 2
/// install every check is skipped and says so. Needs `--features rig`.
/// (proposed 2026-12-05, amended 2026-12-05, awaiting approval)
#[test]
fn sith_bleed() {
    #[cfg(not(feature = "rig"))]
    println!("sith_bleed skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("sith bleed", &kjk::probes::sith_bleed(), 29);
}

/// Storm Bolt, the sample mod in `samples/mods/storm-bolt`
/// (`kjk::probes::power_registry`, `kjk sim probes --only "power
/// registry"`). The mod's row casts as Force Lightning at level 2, for a
/// player and for an enemy, and a save made during its channel loads. The
/// level's digest differs without the mod's power file, and `kjk mod check`
/// refuses each bad power file. Without a KOTOR 2 install every check is
/// skipped and says so. Needs `--features rig`. (proposed 2026-12-05,
/// awaiting approval)
#[test]
fn power_registry() {
    #[cfg(not(feature = "rig"))]
    println!("power_registry skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("power registry", &kjk::probes::power_registry(), 7);
}

/// Form Zero, the sample mod in `samples/mods/form-zero`
/// (`kjk::probes::saber_styles`, `kjk sim probes --only "saber styles"`).
/// Seven checks run duels of made-up fighters on made-up stance sets and
/// need no game data. A player and an enemy matched by a `tags` row stand
/// in the style's set. A style with 900 thousandths of damage deals 90% of
/// the base style's first blow, one with 1100 thousandths of swing time
/// takes 110% of its first swing's ticks, and one with 800 thousandths of
/// block cost spends 80% of its first block's points. Five checks load the
/// mod over the clean KOTOR 2 install: the level's library has the style,
/// the level's digest differs without the mod, a save made with the mod
/// loads, and `kjk mod check` refuses each bad style file. Without a KOTOR 2
/// install those five are skipped and say so. The check of the player's
/// stance set on game data is skipped without Movie Duels. Needs
/// `--features rig`. (proposed 2026-12-05, awaiting approval)
#[test]
fn saber_styles() {
    #[cfg(not(feature = "rig"))]
    println!("saber_styles skipped: run with --features rig (builds kjk's library)");
    #[cfg(feature = "rig")]
    probed("saber styles", &kjk::probes::saber_styles(), 12);
}

/// TSL's workbench, lab station and upgrade bench (`kjk sim probes --only
/// workbench`): breakdowns and the yield by skill, items made, refusals with
/// the game's lines, components as a count, and the upgrade bench's
/// Assemble. The sim alone (proposed 2026-11-17, awaiting approval).
#[test]
fn workbench() {
    probed("workbench", &sim::workshop_probes::probes(), 18);
}

/// Saving and loading (I19, the `saves` crate): a world saved into a saves
/// folder made here, read back and made again goes on as the saved one
/// does, the same hash every tick for 500; the folder lists the latest first
/// and refuses an id that would leave it. A save is refused with the player
/// down or the party in a fight. With a K1 install (else that part is
/// skipped), the same on `end_m01aa` saved during Trask's conversation
/// (which refuses a player's save) and loaded into the module planned again.
#[test]
fn saves_round_trip() {
    let root = std::env::temp_dir().join(format!("kjk-saves-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);

    let level = sim::determinism::proving_ground();
    let mut world = sim::SimWorld::new(Setup::pinned().world, level.clone()).expect("a world");
    walk(&mut world, 300);
    let first = save(&root, &mut world, None);
    let loaded = load(&root, &first, &level);
    assert_eq!(first, "0001", "the first save's number");
    goes_on_alike(world, loaded, "the proving ground");

    let mut quick = sim::SimWorld::new(Setup::pinned().world, level.clone()).expect("a world");
    save(&root, &mut quick, Some(saves::QUICK));
    let listing = saves::list(&root);
    let ids: Vec<&str> = listing.saves.iter().map(|(id, _)| id.as_str()).collect();
    println!("listed {ids:?}, unread {:?}", listing.unread);
    assert_eq!(ids, ["quick", "0001"], "the latest first");
    assert!(
        saves::read(&root, "../0001").is_err(),
        "an id outside the folder"
    );

    refusals(&quick.snapshot(), quick.level());

    let discovery = discovery();
    if discovery.get(vfs::Game::Kotor1).is_none() {
        println!("end_m01aa skipped: no KOTOR install (set KJK_KOTOR1 in .env)");
        let _ = std::fs::remove_dir_all(&root);
        return;
    }
    let source = module_source(&discovery, vfs::Game::Kotor1, "end_m01aa").expect("it opens");
    let request = session::Request::new("k1", "end_m01aa", None, 1);
    let anims = std::sync::Arc::new(sim::motion::AnimTable::stand_in());
    let plan = || session::plan(&source, &request, anims.clone()).expect("it plans");
    let config = sim::WorldConfig {
        seats: 1,
        wanderers: 0,
        ..Setup::pinned().world
    };
    let mut world = sim::SimWorld::new(config, sim::Level::arena()).expect("a world");
    plan().commit(&mut world).expect("it installs");
    let mut talking = None;
    for _ in 0..70 * sim::TICK_HZ {
        walk(&mut world, 1);
        let snapshot = world.snapshot();
        if !snapshot.talk.conversations.is_empty() {
            talking = Some(snapshot);
            break;
        }
    }
    let talking = talking.expect("Trask talks within 70 s");
    assert_eq!(
        saves::refusal(&talking, sim::Seat(0), world.level()).as_deref(),
        Some("You cannot save during a conversation.")
    );
    let id = save(&root, &mut world, None);
    let loaded = load(&root, &id, &plan().level);
    goes_on_alike(world, loaded, "end_m01aa in Trask's conversation");
    let _ = std::fs::remove_dir_all(&root);
}

/// `world` stepped `ticks` on, seat 0 walking about and using what it
/// faces now and then.
fn walk(world: &mut sim::SimWorld, ticks: u64) {
    let rate = sim::TickRate::default();
    let from = world.snapshot().tick;
    for tick in from + 1..=from + ticks {
        let mut input = sim::TickInput::default();
        input.insert(
            sim::Seat(0),
            sim::Command {
                angles: sim::moves::view_angles(0.0, (tick % 2000) as f32 * 0.18),
                forward: if tick % 400 < 300 { 127 } else { 0 },
                buttons: if tick % 97 < 5 { sim::buttons::USE } else { 0 },
                ..sim::Command::default()
            },
        );
        sim::step(
            world,
            tick,
            &input,
            rate.msec(tick),
            sim::StepReason::Authority,
        );
    }
}

/// `world` saved into `root` as `slot` (a new number without one): its id.
fn save(root: &std::path::Path, world: &mut sim::SimWorld, slot: Option<&str>) -> String {
    let snapshot = world.snapshot();
    let meta = saves::Meta {
        name: "approved".into(),
        module: world.level().id().name,
        area: "here".into(),
        saved: saves::now(),
        seats: snapshot.seats(),
        ..saves::Meta::default()
    };
    let save = sim::Save {
        hz: sim::TICK_HZ,
        level: world.level().id(),
        script: world.script_state().clone(),
        snapshot,
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
    };
    saves::write(root, slot, &save, &meta).expect("the save is written")
}

/// The save `id` made again in `level`, as a game loads it.
fn load(root: &std::path::Path, id: &str, level: &sim::Level) -> sim::SimWorld {
    let (save, _) = saves::read(root, id).expect("the save reads");
    save.level.check(level).expect("the save's level");
    let mut world = sim::SimWorld::from_snapshot(&save.snapshot, level.clone()).expect("a world");
    world.set_script_state(save.script);
    world
}

/// Both worlds walked 500 ticks on stay the same, tick by tick.
fn goes_on_alike(mut saved: sim::SimWorld, mut loaded: sim::SimWorld, what: &str) {
    for n in 1..=500 {
        walk(&mut saved, 1);
        walk(&mut loaded, 1);
        let (a, b) = (saved.snapshot().hash(), loaded.snapshot().hash());
        assert_eq!(
            a, b,
            "{what}: the loaded world went another way {n} ticks on"
        );
    }
    println!("{what}: saved and loaded, the same for 500 ticks");
}

/// A quiet moment saves; seat 0 in a fight or down does not.
fn refusals(quiet: &sim::Snapshot, level: &sim::Level) {
    let refusal = |snapshot: &sim::Snapshot| saves::refusal(snapshot, sim::Seat(0), level);
    assert_eq!(refusal(quiet), None, "a quiet moment");
    let mut fighting = quiet.clone();
    fighting.in_combat = true;
    assert_eq!(
        refusal(&fighting).as_deref(),
        Some("You cannot save during combat.")
    );
    use sim::combat::fighter::Life;
    for life in [Life::Downed, Life::Dead] {
        let mut snapshot = quiet.clone();
        let me = snapshot
            .entities
            .iter_mut()
            .find(|entity| entity.kind == sim::Kind::Avatar(sim::Seat(0)))
            .and_then(|entity| entity.fighter.as_mut())
            .expect("seat 0 fights");
        me.life = life;
        assert_eq!(
            refusal(&snapshot).as_deref(),
            Some("You cannot save while you are down."),
            "{life:?}"
        );
    }
}

/// Guests drive companions (I31): `sim::drivers::probes`, the sim alone.
/// The `led_own_walked_by_script` check was added and approved on
/// 2026-11-12. A script's move of the player's own character walks it while
/// a companion leads, as Hendar's gate in K1's Undercity needs. The
/// `played_bodies_agree`, `leader_bolts_break_a_crate` and
/// `leader_blows_on_a_tank_count` checks were proposed on 2026-11-20 and
/// are not yet approved. A companion leading the party is played by its
/// player, in the sim and in its views: its bolts break a locked crate,
/// and its blows on a hostile stasis tank it aims at hurt the tank. The
/// player's own character standing meanwhile is played by its mind.
#[test]
fn guests_drive_companions() {
    probed("drivers", &sim::drivers::probes(), 52);
}

/// Conversations in co-op (I31): `sim::coop_talk::probes`, every phase's
/// cases and the whole scenario run twice ending alike; the sim alone.
/// The check that a dialogue script nobody spoke to begins no conversation
/// with `BeginConversation()`, and a click still does
/// (`unspoken_begins_nothing`, TSL's Handmaiden sisters), awaits approval.
/// So does the check that a conversation's end scripts begin no
/// conversation again (`ending_begins_nothing`, TSLRCM's HK-50s and
/// sisters).
/// The nineteen checks of shared conversations (`shared_*`: free players
/// near the main character's player joining its conversations, and the
/// reply a player takes shown to the others before it runs; issues 636 and
/// 637) await approval.
#[test]
fn dialogue_coop() {
    probed("coop talk", &sim::coop_talk::probes(), 167);
}

/// Scene mode (`docs/DIALOGUE.md`): the scene probe group,
/// `sim::scene_probes::all` (`kjk sim probes scene`), each case on the
/// proving ground with conversations and scripts written there; the sim
/// alone. Approved by the owner 2026-10-17 (do what you think is best).
/// The two saber-rules cases (a scene plays alike under JA, MD and MDA)
/// were approved 2026-11-09. The check that a loaded game plays the
/// area's music as placed (`load_plays_music_as_placed`) was approved
/// 2026-11-12. The check that a random walk beside a shut door never opens
/// it (`random_walk_keeps_door_shut`, #448) was added and approved
/// 2026-11-15. The check that a weapon a script equips in a party member's
/// hand during its conversation stays out (`equipped_in_talk_stays_out`,
/// issue 392) was approved 2026-11-16. The check that a TSL animation row
/// marked looping, played with a duration of -1, plays on
/// (`looping_row_plays_on`, issue 490) awaits approval. The check that a
/// held party member's scripted walk to a door ends at the door's action
/// point, its queued opening opens the door, and its walk goes on after
/// the conversation ends (`held_walk_opens_door`, issue 489) replaces the
/// check that such an opening failed (`party_queue_cannot_open`), and
/// awaits approval. The check that a forced move to a point of a shut
/// door's doorway, short of the panel, arrives there and leaves the door
/// shut (`walks_into_doorway_short_of_door`, issue 501) awaits approval.
/// The check that a walk to an object past a locked door waits for the
/// door and goes through once it opens, while a walk to a place there ends
/// (`object_walk_waits_for_locked_door`, Atris at the Telos academy)
/// awaits approval.
/// The check that a door a script closes waits for a body walking through
/// its doorway but shuts on one standing still there
/// (`door_shuts_on_one_standing`, the apartment door on Citadel Station)
/// awaits approval. The checks that a conversation with no entry to start
/// from lets go of the module's fade in held for one
/// (`empty_talk_lifts_held_fade`), and that a loaded game's area fades in
/// (`load_fades_in`), both issue 645, await approval. The check that a
/// looping animation played until stopped outlives a `ClearAllActions` on
/// its body (`loop_outlives_a_clear`, the broken droid 3CFD on Peragus)
/// awaits approval. The checks that a creature whose file says
/// `NotReorienting` does not turn at a line's start until a script calls
/// `SetOrientOnClick` with TRUE on it, and that `SetOrientOnClick` with
/// FALSE stops any creature from turning (`not_reorienting_no_turn`,
/// `orient_on_click_over_file`, `orient_off_without_file`, issue 1003, the
/// Exile's body on the Ebon Hawk's medbay bed), await approval.
#[test]
fn scene_mode() {
    probed("scene", &sim::scene_probes::all(), 164);
}

/// The party's calls (I31): `sim::party::probes`, among them in combat,
/// a break's freeze and the ready check, and what enters a trigger; the sim
/// alone. The check that the view and the shots agree on whom a player's
/// shot stops on (`shots_stop_as_drawn`: the hostile, never the neutral,
/// the other player only with friendly fire full) awaits approval. So
/// does the check that a member of the party stands as the player's
/// faction (`party_stands_as_the_player`: Bao-Dur's Remote against the
/// storm beasts on Malachor).
#[test]
fn party_calls() {
    probed("party", &sim::party::probes(), 21);
}

/// Which companions a player may choose (`sim::script::party_choice`),
/// shared by the co-op lobby and the party selection screen. Each case runs
/// through both entry points.
#[test]
fn party_choice() {
    probed("party choice", &sim::script::party_choice::probes(), 7);
}

/// The co-op lobby's rules (`session::lobby`): free picks, swaps, refused
/// picks, required companions, a guest leaving, a new save, and a save
/// with no companions.
#[test]
fn coop_lobby() {
    probed("lobby", &session::lobby::probes(), 14);
}

/// Falling and being revived (I31): `sim::falls::probes`, each on the
/// proving ground; the sim alone. A poison that downed a body is gone
/// when it gets up (the owner's report of 2026-10-30).
#[test]
fn downed_and_revive() {
    probed("falls", &sim::falls::probes(), 19);
}

/// A creature put at a chair, its box buried in it where KOTOR's walker
/// stands free on the floor, stands there rather than being lifted onto
/// it: `sim::tucked_probes` (TSL's Jedi Council seated, #277).
#[test]
fn tucked_at_furniture() {
    probed("tucked", &sim::tucked_probes::probes(), 4);
}

/// A door's or placeable's facing, as scripts read and set it, is the way
/// its model's +Y points: its bearing turned a quarter left. A creature
/// made at a placeable's location faces that way, a placeable made at a
/// location turns its +Y to the location's facing, and `SetFacing` assigned
/// to a placeable turns its bearing the same way: `sim::facing_probes`
/// (TSL's Exile lying across the Ebon Hawk's medical bed, the player's
/// torture cage on the Leviathan turned by `SetFacing(180.0)`, and Ebon
/// Hawk cockpit skyboxes made at facing 90°).
#[test]
fn placeable_facing_is_its_front() {
    probed("facing", &sim::facing_probes::probes(), 4);
}

/// A script makes a waypoint from its template, and a party that leaves the
/// module and comes back by the waypoint's tag arrives at it, not at the
/// module's entry: `sim::made_waypoint_probes` (TSLRCM's Red Eclipse scene
/// on the Nar Shaddaa landing pad, issue 519). A script also makes a store
/// from its template, with the template's terms, as Brotherhood of Shadow's
/// merchants make the stores they open (added 2026-11-21, awaiting
/// approval).
#[test]
fn made_waypoint_is_an_arrival() {
    probed("made_waypoint", &sim::made_waypoint_probes::probes(), 3);
}

/// A playthrough's character up on a raised floor its walk's goal is not
/// on steps down where it can walk straight over to, not into a wall on
/// the goal's side: `sim::step_down_probes` (Dantooine's Enclave sublevel,
/// the ledge round the dung pit).
#[test]
fn steps_down_where_it_can_walk() {
    probed("step down", &sim::step_down_probes::probes(), 1);
}

/// A route through a doorway whose walkable floor runs on under the wall
/// beside it keeps every leg one a standing body walks straight along: the
/// legs are moved sideways off the jamb: `sim::doorway_probes` (Nar
/// Shaddaa's refugee quad, its upper level's doors).
#[test]
fn doorway_legs_pass_the_jamb() {
    probed("doorway", &sim::doorway_probes::probes(), 3);
}

/// The player and the companions are solid to each other, as every other
/// character is, and a character that keeps running into another for a
/// second walks through it until the two have parted: `sim::jam_probes`
/// (issue 280).
#[test]
fn characters_solid_and_unstuck() {
    probed("jam", &sim::jam_probes::probes(), 9);
}

/// Companions fighting round a player standing in their way, the host's
/// and a guest's, go round it or wait and never shove it:
/// `sim::push_probes` (Discord report of 2026-11-11; proposed and approved
/// 2026-11-12).
#[test]
fn companions_do_not_shove_players() {
    probed("push", &sim::push_probes::probes(), 3);
}

/// TSL's Force Deflection and Force Redirection are never cast, and they
/// let a character without a lightsaber turn blaster bolts, Redirection
/// back at the shooter: `sim::trace::deflection_probes` (GitHub #425 and
/// a Discord report of 2026-11-14; proposed 2026-11-14, approved
/// on 2026-11-16).
#[test]
fn force_deflection_turns_bolts() {
    probed("deflection", &sim::trace::deflection_probes::probes(), 7);
}

/// Under the Advanced rules a kick needs and uses `duel.kicks.uses`
/// Stamina, a fighter with full Stamina starts no more than 2 kicks in a
/// row, and a player knocked down by a kick is not knocked down by another
/// for `duel.kicks.player_guard_ms`: `sim::trace::duel_probes::kick_probes`
/// (proposed 2026-11-17, awaiting the owner's approval).
#[test]
fn kick_balance() {
    probed("kick", &sim::trace::duel_probes::kick_probes(), 4);
}

/// The party members nobody plays follow and fight beside the body played:
/// `sim::party_fights_probes`, owner's request. The foe carries no items
/// (changed 2026-11-19, awaiting approval).
#[test]
fn unmanned_party_fights() {
    probed("party fights", &sim::party_fights_probes::probes(), 7);
}

/// Control passing on from a fallen leader to the next party member
/// standing, as Tab would pass it, past a guest's companion:
/// `sim::party_fights_probes::passing`, the owner's report of 2026-10-30.
#[test]
fn downed_leader_passes_control() {
    probed("downed switch", &sim::party_fights_probes::passing(), 3);
}

/// Items and levels in co-op (I31): `sim::coop_items::probes`, the
/// scenario's checks and two runs ending alike; the sim alone. The
/// `wrong_class_told_its_guest` check was changed and approved on
/// 2026-11-12. The notice its guest is told now names the reason, a class
/// its character has not taken up.
#[test]
fn coop_items_and_levels() {
    probed("coop items", &sim::coop_items::probes(), 22);
}

/// Items used and upgraded (the owner's bugs of 2026-10-04):
/// `sim::item_uses::probes`, a use taken from the goods, the HUD's kinds
/// as they have them (those for the user's race), Use Item doing what the
/// item's button does or refused when nothing would, a droid's worn items,
/// a lightsaber's crystals fitted and taken out; the sim alone.
#[test]
fn item_uses() {
    probed("item uses", &sim::item_uses::probes(), 30);
}

/// Creatures whose both weapon hands are locked (TSL's B4-D4 / Remote)
/// cannot ready grenades or use consumables.
#[test]
fn hands_locked_blocks_consumables() {
    probed(
        "hands locked consumables",
        &sim::item_uses::hands_locked_probes(),
        2,
    );
}

/// The rulebook's kinds of `spells.2da` rows (`ai.choices.kinds`). Every
/// listed row is a row the engine names, and no row is in two kinds. Every
/// row that works only on droids also has a kind. A row that is never
/// chosen has no kind and no reason.
#[test]
fn choice_kinds() {
    use sim::combat::spells::{NAMED, ROWS_BY_KIND, kind_of_row};
    let mut seen = std::collections::BTreeMap::new();
    for (kind, rows) in ROWS_BY_KIND {
        for &row in rows {
            assert!(
                NAMED.iter().any(|&(_, named)| named == row),
                "{kind:?} lists row {row}, which no label names"
            );
            if let Some(other) = seen.insert(row, kind) {
                panic!("row {row} is both {other:?} and {kind:?}");
            }
            assert_eq!(kind_of_row(row).map(|(found, _)| found), Some(kind));
        }
    }
    // A row that is never chosen has no kind and no reason.
    for row in rules::ai::choices::kinds::NEVER {
        assert!(
            !seen.contains_key(&row),
            "row {row} is never chosen but has a kind"
        );
        let reasons = sim::combat::choose::ROWS_BY_REASON;
        assert!(
            reasons.iter().all(|(_, rows)| !rows.contains(&row)),
            "row {row} is never chosen but has a reason"
        );
    }
    for row in rules::ai::choices::kinds::DROIDS_ONLY {
        assert_eq!(
            kind_of_row(row).map(|(_, droids)| droids),
            Some(true),
            "droids-only row {row} has no kind"
        );
    }
}

/// How the combat AI scores what a character can use
/// (`sim::combat::choose`). Each row names one rule of the chooser. A row
/// expects a score of exactly 0, or a score that passes the threshold.
#[test]
fn choice_scores() {
    use sim::combat::choose::{
        Choice, ChoiceWhy, Foes, Kind, Option_, Scene, SpellFacts, Target, choose, kind_of, score,
        score_with_why,
    };
    const STUN: u16 = 46;
    const DROID_STUN: u16 = 47;
    const LIGHTNING: u16 = 35;
    const DEATH_FIELD: u16 = 11;
    const STORM: u16 = 25;
    const HEAL: u16 = 28;
    const VALOR: u16 = 22;
    const AURA: u16 = 18;
    const RESIST_ENERGY: u16 = 42;
    const BARRIER: u16 = 135;
    const RESIST_FORCE: u16 = 41;
    const SPEED: u16 = 8;
    const BATTLE_MEDITATION: u16 = 138;
    const CAMOUFLAGE: u16 = 156;
    const BATTLE_PRECOGNITION: u16 = 179;
    const BREATH_CONTROL: u16 = 270;
    const MEDPAC: u16 = 64;
    const STIM: u16 = 69;
    const FRAG: u16 = 87;
    const ION_BLAST: u16 = 274;
    const DROID_DESTROY: u16 = 13;
    const REPAIR_KIT: u16 = 84;
    const REVITALIZE: u16 = 173;
    const UNLISTED: u16 = 9999;
    const AFFECT_MIND: u16 = sim::combat::spells::FORCE_POWER_AFFECT_MIND;
    #[derive(Debug, PartialEq)]
    enum Expect {
        Scores,
        Zero,
    }
    use Expect::{Scores, Zero};
    let offer = |choice: Choice| {
        let (Choice::Power(row) | Choice::Item(row) | Choice::Grenade(row)) = choice;
        let (kind, droids_only) = kind_of(row, None).expect("a listed row");
        let none = sim::combat::force::Shapes::none();
        Option_ {
            choice,
            kind,
            droids_only,
            running: false,
            heals_caster: matches!(choice, Choice::Power(row)
                if sim::combat::choose::heals_caster(row, none, true)),
        }
    };
    let running = |choice: Choice| Option_ {
        running: true,
        ..offer(choice)
    };
    let unlisted_buff = Option_ {
        choice: Choice::Power(UNLISTED),
        kind: Kind::Buff,
        droids_only: false,
        running: false,
        heals_caster: false,
    };
    let foe = Target {
        in_reach: false,
        disabled: false,
        staggered: false,
        droid: false,
        hostiles_near: 0,
        allies_near: 0,
    };
    let pair = Target {
        hostiles_near: 1,
        ..foe
    };
    let enemy = Scene {
        now: 60_000,
        fight_ms: 20_000,
        intense: false,
        companion: false,
        own_health: 1.0,
        lowest_ally_health: 1.0,
        own_droid: false,
        own_blade: false,
        foes: Foes::default(),
        intense_buff: false,
        target: Some(foe),
    };
    // A scene in the opening of a fight, `fight_ms` after it began.
    let opening = |fight_ms: u64| Scene { fight_ms, ..enemy };
    let facing = |foes: Foes| Scene {
        foes,
        ..opening(1000)
    };
    let companion = Scene {
        companion: true,
        ..enemy
    };
    let at = |target: Target| Scene {
        target: Some(target),
        ..enemy
    };
    let hurt = |health: f32| Scene {
        lowest_ally_health: health,
        ..enemy
    };
    let hurt_self = |health: f32, own_droid: bool| Scene {
        own_health: health,
        lowest_ally_health: health,
        own_droid,
        ..enemy
    };
    let rows: Vec<(&str, Option_, Scene, Expect)> = vec![
        (
            "grenade, one target",
            offer(Choice::Grenade(FRAG)),
            enemy,
            Zero,
        ),
        (
            "grenade, two targets, ally near",
            offer(Choice::Grenade(FRAG)),
            at(Target {
                allies_near: 1,
                ..pair
            }),
            Zero,
        ),
        (
            "grenade, two targets, calm, companion",
            offer(Choice::Grenade(FRAG)),
            Scene {
                target: Some(pair),
                ..companion
            },
            Zero,
        ),
        (
            "grenade, two targets, intense, companion",
            offer(Choice::Grenade(FRAG)),
            Scene {
                target: Some(pair),
                intense: true,
                ..companion
            },
            Scores,
        ),
        (
            "grenade, two targets, calm, enemy",
            offer(Choice::Grenade(FRAG)),
            at(pair),
            Scores,
        ),
        (
            "storm, one target, out of reach",
            offer(Choice::Power(STORM)),
            enemy,
            Scores,
        ),
        (
            "storm, one target, in reach",
            offer(Choice::Power(STORM)),
            at(Target {
                in_reach: true,
                ..foe
            }),
            Scores,
        ),
        (
            "storm, one target, staggered in reach",
            offer(Choice::Power(STORM)),
            at(Target {
                in_reach: true,
                staggered: true,
                ..foe
            }),
            Scores,
        ),
        (
            "storm, two targets",
            offer(Choice::Power(STORM)),
            at(pair),
            Scores,
        ),
        (
            "storm, two targets, ally near",
            offer(Choice::Power(STORM)),
            at(Target {
                allies_near: 1,
                ..pair
            }),
            Scores,
        ),
        (
            "death field, one target, out of reach",
            offer(Choice::Power(DEATH_FIELD)),
            enemy,
            Scores,
        ),
        (
            "death field, two targets, ally near",
            offer(Choice::Power(DEATH_FIELD)),
            at(Target {
                allies_near: 1,
                ..pair
            }),
            Scores,
        ),
        (
            "stun on a stunned target",
            offer(Choice::Power(STUN)),
            at(Target {
                disabled: true,
                ..foe
            }),
            Zero,
        ),
        (
            "stun on a standing target",
            offer(Choice::Power(STUN)),
            enemy,
            Scores,
        ),
        (
            "stun on a droid",
            offer(Choice::Power(STUN)),
            at(Target { droid: true, ..foe }),
            Zero,
        ),
        (
            "droid stun on a living target",
            offer(Choice::Power(DROID_STUN)),
            enemy,
            Zero,
        ),
        (
            "droid stun on a droid",
            offer(Choice::Power(DROID_STUN)),
            at(Target { droid: true, ..foe }),
            Scores,
        ),
        (
            "Droid Destroy style damage, droids only, living target",
            offer(Choice::Power(ION_BLAST)),
            enemy,
            Zero,
        ),
        (
            "Droid Destroy style damage, droids only, droid target, out of reach",
            offer(Choice::Power(ION_BLAST)),
            at(Target { droid: true, ..foe }),
            Scores,
        ),
        (
            "area damage, droids only, living cluster",
            offer(Choice::Power(DROID_DESTROY)),
            at(pair),
            Zero,
        ),
        (
            "lightning, target in reach",
            offer(Choice::Power(LIGHTNING)),
            at(Target {
                in_reach: true,
                ..foe
            }),
            Scores,
        ),
        (
            "lightning, target out of reach",
            offer(Choice::Power(LIGHTNING)),
            enemy,
            Scores,
        ),
        (
            "lightning, staggered target in reach",
            offer(Choice::Power(LIGHTNING)),
            at(Target {
                in_reach: true,
                staggered: true,
                ..foe
            }),
            Scores,
        ),
        (
            "lightning, no target",
            offer(Choice::Power(LIGHTNING)),
            Scene {
                target: None,
                ..enemy
            },
            Zero,
        ),
        (
            "heal, ally at 0.6",
            offer(Choice::Power(HEAL)),
            hurt(0.6),
            Zero,
        ),
        (
            "heal, ally at 0.45",
            offer(Choice::Power(HEAL)),
            hurt(0.45),
            Scores,
        ),
        (
            "heal, ally at 0.2",
            offer(Choice::Power(HEAL)),
            hurt(0.2),
            Scores,
        ),
        (
            "heal power, own health 0.9, ally at 0.2",
            offer(Choice::Power(HEAL)),
            Scene {
                own_health: 0.9,
                ..hurt(0.2)
            },
            Scores,
        ),
        (
            "medpac, enemy, own health 0.9, ally at 0.2",
            offer(Choice::Item(MEDPAC)),
            Scene {
                own_health: 0.9,
                ..hurt(0.2)
            },
            Zero,
        ),
        (
            "repair kit on a living character",
            offer(Choice::Item(REPAIR_KIT)),
            hurt_self(0.2, false),
            Zero,
        ),
        (
            "repair kit on a hurt droid",
            offer(Choice::Item(REPAIR_KIT)),
            hurt_self(0.2, true),
            Scores,
        ),
        (
            "medpac on a hurt droid",
            offer(Choice::Item(MEDPAC)),
            hurt_self(0.2, true),
            Zero,
        ),
        // Revitalize is offered only when a member of the party has fallen,
        // so it scores as a heal for a character with no hit points.
        (
            "revitalize, everyone at full health",
            offer(Choice::Power(REVITALIZE)),
            enemy,
            Scores,
        ),
        (
            "heal, ally at 0.2, no target",
            offer(Choice::Power(HEAL)),
            Scene {
                target: None,
                ..hurt(0.2)
            },
            Scores,
        ),
        // Force Aura's reason is always true. It keeps the opening's rule.
        (
            "buff at 6000 ms (still in opening)",
            offer(Choice::Power(AURA)),
            opening(6000),
            Scores,
        ),
        (
            "buff at 20000 ms (after opening)",
            offer(Choice::Power(AURA)),
            opening(20_000),
            Zero,
        ),
        (
            "buff already running",
            running(Choice::Power(AURA)),
            opening(1000),
            Zero,
        ),
        (
            "buff at 1000 ms, no target",
            offer(Choice::Power(AURA)),
            Scene {
                target: None,
                ..opening(1000)
            },
            Scores,
        ),
        // A row from a mod that the reasons do not list behaves as Force
        // Aura does.
        (
            "unlisted buff at 1000 ms",
            unlisted_buff,
            opening(1000),
            Scores,
        ),
        (
            "unlisted buff at 20000 ms",
            unlisted_buff,
            opening(20_000),
            Zero,
        ),
        // Each reason, true and false, in the opening, and tactical buffs
        // after the opening too.
        (
            "energy resistance, an enemy with energy damage",
            offer(Choice::Power(RESIST_ENERGY)),
            facing(Foes {
                energy: true,
                ..Foes::default()
            }),
            Scores,
        ),
        (
            "energy resistance, no enemy with energy damage",
            offer(Choice::Power(RESIST_ENERGY)),
            facing(Foes {
                physical: true,
                force: true,
                ..Foes::default()
            }),
            Zero,
        ),
        (
            "energy resistance, an enemy with energy damage, at 20000 ms",
            offer(Choice::Power(RESIST_ENERGY)),
            Scene {
                foes: Foes {
                    energy: true,
                    ..Foes::default()
                },
                ..opening(20_000)
            },
            Scores,
        ),
        (
            "barrier, an enemy with physical damage",
            offer(Choice::Power(BARRIER)),
            facing(Foes {
                physical: true,
                ..Foes::default()
            }),
            Scores,
        ),
        (
            "barrier, no enemy with physical damage",
            offer(Choice::Power(BARRIER)),
            facing(Foes {
                energy: true,
                force: true,
                ..Foes::default()
            }),
            Zero,
        ),
        (
            "resist force, an enemy with Force powers",
            offer(Choice::Power(RESIST_FORCE)),
            facing(Foes {
                force: true,
                ..Foes::default()
            }),
            Scores,
        ),
        (
            "resist force, no enemy with Force powers",
            offer(Choice::Power(RESIST_FORCE)),
            facing(Foes {
                energy: true,
                physical: true,
                ..Foes::default()
            }),
            Zero,
        ),
        (
            "speed, holding a blade",
            offer(Choice::Power(SPEED)),
            Scene {
                own_blade: true,
                ..opening(1000)
            },
            Scores,
        ),
        (
            "speed, holding a blaster",
            offer(Choice::Power(SPEED)),
            opening(1000),
            Zero,
        ),
        // Valor's reason is an intense fight. It may be cast at any time
        // while the fight is intense.
        (
            "valor, intense, opening",
            offer(Choice::Power(VALOR)),
            Scene {
                intense: true,
                ..opening(1000)
            },
            Scores,
        ),
        (
            "valor, calm, opening",
            offer(Choice::Power(VALOR)),
            opening(1000),
            Zero,
        ),
        (
            "valor, intense, after the opening",
            offer(Choice::Power(VALOR)),
            Scene {
                intense: true,
                ..enemy
            },
            Scores,
        ),
        (
            "valor, calm, after the opening",
            offer(Choice::Power(VALOR)),
            enemy,
            Zero,
        ),
        // After the opening, an intense buff is offered only while no
        // intense buff runs on the character, such as Valor.
        (
            "battle meditation, intense, after the opening, valor running",
            offer(Choice::Power(BATTLE_MEDITATION)),
            Scene {
                intense: true,
                intense_buff: true,
                ..enemy
            },
            Zero,
        ),
        (
            "battle meditation, intense, after the opening, no intense buff running",
            offer(Choice::Power(BATTLE_MEDITATION)),
            Scene {
                intense: true,
                ..enemy
            },
            Scores,
        ),
        (
            "battle meditation, intense, opening, valor running",
            offer(Choice::Power(BATTLE_MEDITATION)),
            Scene {
                intense: true,
                intense_buff: true,
                ..opening(1000)
            },
            Zero,
        ),
        (
            "valor, intense, already running",
            running(Choice::Power(VALOR)),
            Scene {
                intense: true,
                ..enemy
            },
            Zero,
        ),
        (
            "medpac, companion, ally at 0.1",
            offer(Choice::Item(MEDPAC)),
            Scene {
                own_health: 0.1,
                lowest_ally_health: 0.1,
                ..companion
            },
            Zero,
        ),
        (
            "stim, companion, intense, opening",
            offer(Choice::Item(STIM)),
            Scene {
                fight_ms: 1000,
                intense: true,
                ..companion
            },
            Zero,
        ),
        (
            "medpac, enemy, own health 0.2",
            offer(Choice::Item(MEDPAC)),
            Scene {
                own_health: 0.2,
                lowest_ally_health: 0.2,
                ..enemy
            },
            Scores,
        ),
    ];
    let threshold = rules::ai::choices::THRESHOLD;
    for (name, option, scene, expect) in &rows {
        let found = score(option, scene);
        let passes = match expect {
            Scores => found >= threshold,
            Zero => found == 0.0,
        };
        assert!(passes, "{name}: expected {expect:?}, scored {found}");
    }
    let heal = offer(Choice::Power(HEAL));
    assert!(
        score(&heal, &hurt(0.2)) > score(&heal, &hurt(0.45)),
        "a heal scores higher the lower the ally's health is"
    );
    assert_eq!(choose(&[], &enemy, 0.0), None, "no options");
    let tie = [
        offer(Choice::Power(RESIST_ENERGY)),
        offer(Choice::Power(LIGHTNING)),
    ];
    let energy_opening = Scene {
        foes: Foes {
            energy: true,
            ..Foes::default()
        },
        ..opening(1000)
    };
    let lightning_or_stun = [offer(Choice::Power(LIGHTNING)), offer(Choice::Power(STUN))];
    let stun_or_heal = [offer(Choice::Power(STUN)), heal];
    let picks = [
        (
            "a tie, pick 0.0",
            &tie[..],
            energy_opening,
            0.0,
            Choice::Power(RESIST_ENERGY),
        ),
        (
            "a tie, pick 0.999",
            &tie[..],
            energy_opening,
            0.999,
            Choice::Power(LIGHTNING),
        ),
        (
            "far damage before a stun, pick 0.999",
            &lightning_or_stun[..],
            enemy,
            0.999,
            Choice::Power(LIGHTNING),
        ),
        (
            "a heal before a stun, pick 0.0",
            &stun_or_heal[..],
            hurt(0.4),
            0.0,
            Choice::Power(HEAL),
        ),
        (
            "a heal before a stun, pick 0.999",
            &stun_or_heal[..],
            hurt(0.4),
            0.999,
            Choice::Power(HEAL),
        ),
    ];
    for (name, options, scene, pick, expected) in picks {
        assert_eq!(choose(options, &scene, pick), Some(expected), "{name}");
    }
    let cluster_three = at(Target {
        hostiles_near: 2,
        ..foe
    });
    assert_eq!(
        choose(
            &[
                offer(Choice::Power(LIGHTNING)),
                offer(Choice::Power(STUN)),
                offer(Choice::Power(STORM)),
            ],
            &cluster_three,
            0.0,
        ),
        Some(Choice::Power(STORM)),
        "3-enemy Force Storm outranks Stun and single-target Lightning"
    );
    assert_eq!(
        choose(
            &[
                offer(Choice::Power(AURA)),
                offer(Choice::Power(RESIST_ENERGY))
            ],
            &energy_opening,
            0.0,
        ),
        Some(Choice::Power(RESIST_ENERGY)),
        "counter-buff Energy Resistance outranks generic Force Aura"
    );
    assert_eq!(
        score_with_why(
            &offer(Choice::Item(MEDPAC)),
            &Scene {
                own_health: 0.2,
                ..enemy
            },
        )
        .map(|(_, why)| why),
        Some(ChoiceWhy::OwnHealth),
        "medpac reports own health reason"
    );
    assert_eq!(
        score_with_why(&offer(Choice::Power(REVITALIZE)), &enemy).map(|(_, why)| why),
        Some(ChoiceWhy::FallenAlly),
        "revitalize reports fallen ally reason"
    );
    assert_eq!(
        score_with_why(&heal, &hurt(0.2)).map(|(_, why)| why),
        Some(ChoiceWhy::AllyHealth),
        "heal power reports ally health reason"
    );
    assert_eq!(
        score_with_why(
            &offer(Choice::Power(LIGHTNING)),
            &at(Target {
                staggered: true,
                ..foe
            }),
        ),
        Some((
            rules::ai::choices::scores::STAGGER_DAMAGE,
            ChoiceWhy::Staggered
        )),
        "staggered target out of reach scores stagger damage with staggered reason"
    );
    assert_eq!(
        score_with_why(
            &offer(Choice::Power(LIGHTNING)),
            &at(Target {
                in_reach: true,
                ..foe
            }),
        ),
        Some((rules::ai::choices::scores::MELEE_DAMAGE, ChoiceWhy::InReach)),
        "in-reach non-staggered target scores melee damage with in-reach reason"
    );
    const {
        assert!(
            rules::ai::choices::scores::MELEE_DAMAGE + rules::ai::choices::TIE
                < rules::ai::choices::scores::PLAIN_BUFF,
            "in-reach damage does not tie with plain buffs or out-of-reach casts"
        );
    }
    let fact = |hostile: bool, category: u16| Some(SpellFacts { hostile, category });
    let kinds = [
        (
            "a listed row wins over the flag",
            STUN,
            fact(true, 0),
            Some((Kind::Disable, false)),
        ),
        (
            "a listed droids-only row",
            DROID_STUN,
            fact(false, 0),
            Some((Kind::Disable, true)),
        ),
        (
            "an unlisted hostile row",
            UNLISTED,
            fact(true, 0),
            Some((Kind::Damage, false)),
        ),
        (
            "an unlisted hostile damage row",
            UNLISTED,
            fact(true, 0x1101),
            Some((Kind::Damage, false)),
        ),
        (
            "an unlisted hostile area damage row",
            UNLISTED,
            fact(true, 0x2101),
            Some((Kind::AreaDamage, false)),
        ),
        (
            "an unlisted hostile disable row",
            UNLISTED,
            fact(true, 0x1201),
            Some((Kind::Disable, false)),
        ),
        (
            "an unlisted hostile debuff row",
            UNLISTED,
            fact(true, 0x1011),
            Some((Kind::Disable, false)),
        ),
        (
            "an unlisted friendly row",
            UNLISTED,
            fact(false, 0x1808),
            Some((Kind::Buff, false)),
        ),
        (
            "an unlisted friendly heal row",
            UNLISTED,
            fact(false, 0x2441),
            Some((Kind::Heal, false)),
        ),
        ("an unlisted row without facts", UNLISTED, None, None),
        // A row of the games' own that no kind lists is never a choice,
        // whatever its talent facts say.
        (
            "affect mind, a named row in no kind list, friendly",
            AFFECT_MIND,
            fact(false, 0),
            None,
        ),
        (
            "affect mind, a named row in no kind list, hostile",
            AFFECT_MIND,
            fact(true, 0),
            None,
        ),
        // The games' own rows that the engine does not name and the
        // rulebook never lets a character choose (`ai.choices.kinds.never`).
        (
            "force camouflage, friendly",
            CAMOUFLAGE,
            fact(false, 0),
            None,
        ),
        (
            "battle precognition, friendly",
            BATTLE_PRECOGNITION,
            fact(false, 0),
            None,
        ),
        (
            "breath control, friendly",
            BREATH_CONTROL,
            fact(false, 0),
            None,
        ),
    ];
    for (name, row, hostile, expected) in kinds {
        assert_eq!(kind_of(row, hostile), expected, "{name}");
    }
}

/// The wait after a choice stays inside its tier's least and most for the
/// lowest and the highest `pick`.
#[test]
fn choice_waits() {
    use rules::ai::choices::wait_ms::{BOSS, ORDINARY, SKILLED};
    use sim::combat::pace::Tier;
    for (tier, [least, most]) in [
        (Tier::Ordinary, ORDINARY),
        (Tier::Skilled, SKILLED),
        (Tier::Boss, BOSS),
    ] {
        for pick in [0.0, 0.999] {
            let wait = sim::combat::choose::wait_ms(tier, pick);
            assert!(
                (least..=most).contains(&wait),
                "{tier:?} at pick {pick} waits {wait} ms, outside {least} to {most}"
            );
        }
    }
}

/// The tiers and chances of special saber moves (`ai.choices.specials`) and
/// the rules of escapes (`ai.choices.escapes`), one row a case. A fighter
/// with a melee weapon that is not a lightsaber is an elite with a second or
/// third rank of a melee feat attack, or with a tag in
/// `data/duel_skilled.txt`. An Ordinary elite and an Ordinary companion are
/// Skilled, and a tier the bench forced stays. A companion from level 15
/// takes the Boss chance. A Skilled fighter starts a special move one time
/// in 10 and a Boss one time in 4. An Ordinary fighter never does. A
/// restrained fighter does so only as a Boss under the Advanced rules. Under
/// the Jedi Academy rules a special move is paid from the older bar. A
/// fighter escapes to the side away from a danger. The katas and the jump
/// attacks are the long moves, and a long move needs a stunned or knocked
/// down target, or a tired one that stands still. A special move missed when
/// the fighter did not hit its target after it began. (proposed 2026-11-21,
/// changed 2026-11-21, awaiting approval)
#[test]
fn choice_specials() {
    use rules::ai::choices::specials::{COMPANION_BOSS_LEVEL, SKILLED_ONE_IN};
    use rules::ai::duelling::tiers::SPECIAL_ONE_IN as BOSS_ONE_IN;
    use sim::combat::pace::{
        Tier, elite, lifted_tier, pays_older, side_away, special_one_in, veteran,
    };
    // Holds a melee weapon, knows a second rank, its tag, and whether it is
    // an elite.
    let elites = [
        (true, true, "g_thug", true),
        (true, false, "kas25_mandalor01", true),
        (true, false, "KAS25_MANDALOR01", true),
        (false, true, "kas25_mandalor01", false),
        (true, false, "g_thug", false),
    ];
    for (melee, second, tag, want) in elites {
        assert_eq!(
            elite(melee, second, tag),
            want,
            "elite {melee} {second} {tag}"
        );
    }
    // The tier found, the tier forced, elite, companion, and the tier.
    let tiers = [
        (Tier::Ordinary, None, true, false, Tier::Skilled),
        (Tier::Ordinary, None, false, true, Tier::Skilled),
        (Tier::Ordinary, None, false, false, Tier::Ordinary),
        (
            Tier::Ordinary,
            Some(Tier::Ordinary),
            true,
            true,
            Tier::Ordinary,
        ),
        (Tier::Skilled, None, true, true, Tier::Skilled),
        (Tier::Boss, None, true, true, Tier::Boss),
    ];
    for (found, forced, is_elite, companion, want) in tiers {
        let got = lifted_tier(found, forced, is_elite, companion);
        assert_eq!(
            got, want,
            "{found:?} forced {forced:?} elite {is_elite} companion {companion}"
        );
    }
    // A companion or not, its level, and whether it is a veteran.
    let veterans = [
        (true, COMPANION_BOSS_LEVEL, true),
        (true, COMPANION_BOSS_LEVEL - 1, false),
        (false, COMPANION_BOSS_LEVEL + 5, false),
    ];
    for (companion, level, want) in veterans {
        assert_eq!(
            veteran(companion, level),
            want,
            "companion {companion} level {level}"
        );
    }
    // The tier, veteran, restrained, the Advanced rules, and the chance.
    let chances = [
        (Tier::Ordinary, false, false, true, None),
        (Tier::Ordinary, true, false, false, None),
        (Tier::Skilled, false, false, true, Some(SKILLED_ONE_IN)),
        (Tier::Skilled, false, false, false, Some(SKILLED_ONE_IN)),
        (Tier::Skilled, true, false, false, Some(BOSS_ONE_IN)),
        (Tier::Boss, false, false, false, Some(BOSS_ONE_IN)),
        (Tier::Skilled, false, true, true, None),
        (Tier::Boss, false, true, true, Some(BOSS_ONE_IN)),
        (Tier::Boss, false, true, false, None),
    ];
    for (tier, vet, restrained, duel, want) in chances {
        let got = special_one_in(tier, vet, restrained, duel);
        assert_eq!(
            got, want,
            "{tier:?} veteran {vet} restrained {restrained} advanced {duel}"
        );
    }
    // The older bar (hundredths), its size, the cost in percent, and
    // whether the fighter pays.
    let purses = [
        (5000, 100, 50, true),
        (4999, 100, 50, false),
        (10_000, 0, 10, false),
    ];
    for (older, pool, percent, want) in purses {
        assert_eq!(
            pays_older(older, pool, percent),
            want,
            "{older} of {pool} for {percent}%"
        );
    }
    assert_eq!(
        (side_away(12.0), side_away(-3.0), side_away(0.0)),
        (-1, 1, 1)
    );
    // The long moves are the katas and the jump attacks.
    use sim::combat::pace::Special;
    let long: Vec<bool> = ["lunge", "kata", "flip_slash", "leap", "jump_attack", "spin"]
        .iter()
        .filter_map(|name| Special::named(name))
        .map(Special::long)
        .collect();
    assert_eq!(long, [false, true, false, false, true, false], "long moves");
    use sim::combat::saber::Style;
    assert!(!Special::JumpAttack.long_for(Some(Style::Dual)));
    assert!(Special::JumpAttack.long_for(Some(Style::Staff)));
    // A special move that began at 5 seconds missed unless the fighter hit
    // its target at or after then.
    use sim::combat::pace::{SpecialWhy, long_allowed, missed};
    let misses = [
        (5_000, 0, true),
        (5_000, 4_999, true),
        (5_000, 5_000, false),
        (5_000, 6_000, false),
    ];
    for (began, hit, want) in misses {
        assert_eq!(missed(began, hit), want, "began {began} hit {hit}");
    }
    // A long move needs a disabled target, or a tired one that stands
    // still. The drift is away and around, in units a second.
    let fast = rules::ai::choices::specials::LEAVING_M_S / collision::UNIT;
    let longs = [
        (SpecialWhy::Disabled, [0.0, 0.0], true),
        (SpecialWhy::Tired, [0.0, 0.0], true),
        (SpecialWhy::Tired, [0.0, fast * 0.9], false),
        (SpecialWhy::Staggered, [0.0, 0.0], false),
        (SpecialWhy::Coming, [0.0, 0.0], false),
        (SpecialWhy::BlocksStill, [0.0, 0.0], false),
    ];
    for (why, drift, want) in longs {
        assert_eq!(long_allowed(why, drift), want, "{why:?} at {drift:?}");
    }
}

/// The feat line the combat AI takes against its target
/// (`sim::combat::choose::feat_line`, `ai.choices.feats`). Each row is one
/// case. A fighter takes Flurry against a staggered or tired target, Power
/// Attack against a target that blocks, and Critical Strike otherwise. A
/// fighter that does not know the preferred line takes the next line whose
/// reason holds. A gunner takes Rapid Shot against a close or charging
/// target, Sniper Shot against a far target that stands still, and Power
/// Blast against a target that does not block. A gunner with no line whose
/// reason holds falls back on Power Blast, or else on the first other line
/// it knows (changed 2026-11-21). A gunner fires the special of its line in
/// use when that line's reason holds or when it is the line it falls back
/// on. A changed line is kept for exactly the hold. (proposed 2026-11-20,
/// awaiting approval)
#[test]
fn choice_feats() {
    use rules::ai::choices::feats::{CLOSE_M, FAR_M, HOLD_MS};
    use sim::combat::bar::FeatLine::{self, *};
    use sim::combat::choose::{FeatSight, FeatWhy, feat_kept, feat_line, fire_reason};
    let mid = (CLOSE_M + FAR_M) / 2.0;
    let plain = FeatSight {
        distance_m: mid,
        ..FeatSight::default()
    };
    let all: &[FeatLine] = &FeatLine::ALL;
    let no_flurry: &[FeatLine] = &[PowerAttack, CriticalStrike];
    let blast_only: &[FeatLine] = &[PowerBlast];
    let blast_and_rapid: &[FeatLine] = &[PowerBlast, RapidShot];
    let blocking = FeatSight {
        blocks: true,
        ..plain
    };
    // A case's name, what the character sees, whether it holds a gun, the
    // lines it knows, and the line and reason it takes.
    type Case<'a> = (
        &'a str,
        FeatSight,
        bool,
        &'a [FeatLine],
        Option<(FeatLine, FeatWhy)>,
    );
    let cases: [Case; 14] = [
        (
            "plain melee",
            plain,
            false,
            all,
            Some((CriticalStrike, FeatWhy::Plain)),
        ),
        (
            "staggered",
            FeatSight {
                staggered: true,
                blocks: true,
                ..plain
            },
            false,
            all,
            Some((Flurry, FeatWhy::Staggered)),
        ),
        (
            "tired",
            FeatSight {
                tired: true,
                ..plain
            },
            false,
            all,
            Some((Flurry, FeatWhy::Tired)),
        ),
        (
            "blocks",
            FeatSight {
                blocks: true,
                ..plain
            },
            false,
            all,
            Some((PowerAttack, FeatWhy::Blocks)),
        ),
        (
            "staggered blocker without Flurry",
            FeatSight {
                staggered: true,
                blocks: true,
                ..plain
            },
            false,
            no_flurry,
            Some((PowerAttack, FeatWhy::Blocks)),
        ),
        ("no melee line", plain, false, &[], None),
        (
            "close",
            FeatSight {
                distance_m: CLOSE_M,
                ..plain
            },
            true,
            all,
            Some((RapidShot, FeatWhy::Close)),
        ),
        (
            "charging",
            FeatSight {
                charging: true,
                distance_m: FAR_M,
                still: true,
                ..plain
            },
            true,
            all,
            Some((RapidShot, FeatWhy::Charging)),
        ),
        (
            "far and still",
            FeatSight {
                distance_m: FAR_M,
                still: true,
                ..plain
            },
            true,
            all,
            Some((SniperShot, FeatWhy::FarAndStill)),
        ),
        (
            "not blocking",
            plain,
            true,
            all,
            Some((PowerBlast, FeatWhy::NotBlocking)),
        ),
        (
            "blocking at middle distance",
            blocking,
            true,
            blast_only,
            Some((PowerBlast, FeatWhy::Plain)),
        ),
        (
            "blocking, Rapid Shot known but not close",
            blocking,
            true,
            blast_and_rapid,
            Some((PowerBlast, FeatWhy::Plain)),
        ),
        (
            "far but moving",
            FeatSight {
                distance_m: FAR_M,
                ..plain
            },
            true,
            &[SniperShot],
            Some((SniperShot, FeatWhy::Plain)),
        ),
        ("no gun line", plain, true, &[], None),
    ];
    for (name, sight, gun, known, expected) in cases {
        let got = feat_line(&sight, gun, |line| known.contains(&line));
        assert_eq!(got, expected, "{name}");
    }
    let close_blocker = FeatSight {
        distance_m: CLOSE_M,
        ..blocking
    };
    // A case's name, the line in use, what the gunner sees, the lines it
    // knows, and why it fires.
    type Fire<'a> = (
        &'a str,
        FeatLine,
        FeatSight,
        &'a [FeatLine],
        Option<FeatWhy>,
    );
    let fires: [Fire; 4] = [
        (
            "its own reason",
            PowerBlast,
            plain,
            blast_and_rapid,
            Some(FeatWhy::NotBlocking),
        ),
        (
            "the fallback",
            PowerBlast,
            blocking,
            blast_and_rapid,
            Some(FeatWhy::Plain),
        ),
        (
            "a better line has a reason",
            PowerBlast,
            close_blocker,
            blast_and_rapid,
            None,
        ),
        (
            "not the fallback",
            RapidShot,
            blocking,
            blast_and_rapid,
            None,
        ),
    ];
    for (name, line, sight, known, expected) in fires {
        let got = fire_reason(line, &sight, |line| known.contains(&line));
        assert_eq!(got, expected, "fires: {name}");
    }
    let changed = 1_000;
    for (now, changed_at, expected) in [
        (changed + HOLD_MS - 1, changed, true),
        (changed + HOLD_MS, changed, false),
        (changed, 0, false),
    ] {
        assert_eq!(
            feat_kept(now, changed_at),
            expected,
            "at {now} ms after a change at {changed_at}"
        );
    }
}

/// The feat line the combat AI sets on a weapon (`kjk sim probes --only
/// "feat steering"`, `sim::combat::picks::Picks::steer`). The AI sets the line
/// of two blades, a staff and a pistol. It does not set a line the
/// character does not know, a pistol's line already in use, or a line on a
/// single blade, whose style is its line. It never changes a line the
/// player picked with the next-feat key or the action bar, also when the
/// player clicked the line already in use (added 2026-11-21). Its own
/// choice leaves no mark, so
/// it may change the line again. The player's mark comes back from its
/// bytes, and old bytes read no mark. (proposed 2026-11-20, awaiting
/// approval)
#[test]
fn choice_feat_picks() {
    probed("feat steering", &sim::picks_probes::steer_probes(), 1);
}

/// The feat line a fighter chooses itself in a fight (`kjk sim probes
/// --only "feat choices"`). An enemy with a single lightsaber fights in the
/// strong style against a lit lightsaber, in the fast style against a tired
/// target, and in the medium style otherwise. It keeps the fast style for 6
/// seconds after its target stops being tired. A style it chooses while it
/// chains its swings applies as a new swing begins, within 2.5 seconds, and
/// never in the middle of a swing. A companion with two lightsabers takes
/// Flurry against a tired enemy, and keeps a line the player picked. An
/// enemy with two lightsabers and an enemy with a pistol change no line
/// for 6 seconds after a change. An enemy with a pistol takes Rapid Shot
/// against a close target and fires it. An enemy that knows only Power
/// Blast fires it at a creature with a lit lightsaber. (proposed
/// 2026-11-20, awaiting approval)
#[test]
fn feat_choices() {
    probed("feat choices", &sim::feat_choice_probes::probes(), 11);
}

/// The special saber moves and escapes a fighter starts itself
/// (`sim::special_choice_probes`). A Mandalorian, Skilled by its tag, starts
/// a special move within 40 attacks under both rule sets, and a companion
/// with a vibroblade does too. A Skilled fighter rolls or cartwheels away
/// from a grenade that rests beside it within 3 seconds under both rule
/// sets. An ordinary enemy, and a Mandalorian its scripts set to attack
/// only, start neither in 30 seconds. A Mandalorian at a target that stands
/// still starts no kata. A Boss at a player who circles it starts no special
/// move in 20 attacks (10 under the Advanced rules). A companion starts a
/// kata against a stunned foe. After each special move that missed, a Boss
/// waits the wait after a miss. A Boss's pace alone starts special moves at
/// a still target and none at a target that runs away or around it, under
/// both rule sets. (proposed 2026-11-21, changed 2026-11-21, awaiting
/// approval)
#[test]
fn special_choices() {
    probed("special choices", &sim::special_choice_probes::probes(), 15);
}

/// Whether a fight is intense for the party (`sim::combat::choose`), how
/// long it stays intense, and how many items of a kind a companion keeps.
/// An enemy finds an intense fight with the sides swapped, and casts an
/// intense-fight buff only then (staged cases added 2026-11-19, awaiting
/// approval).
#[test]
fn intense_fights() {
    use rules::ai::choices::{INTENSE_HOLD_MS, KEEP_ITEMS};
    use sim::combat::choose::{Member, held_until, intense, intense_now, may_spend};
    let at = |level: u8, health: f32, boss: bool| Member {
        level,
        health,
        boss,
    };
    let many = |count: usize, level: u8| vec![at(level, 1.0, false); count];
    let boss = |level: u8| vec![at(level, 1.0, true)];
    let hurt_party = |health: f32| vec![at(10, 1.0, false), at(10, health, false)];
    let cases: [(&str, Vec<Member>, Vec<Member>, bool); 7] = [
        ("weaker hostiles", many(3, 10), many(2, 5), false),
        ("equal strength", many(3, 10), many(3, 10), true),
        ("a boss counts double", many(3, 10), boss(15), true),
        ("four hostiles", many(3, 10), many(4, 1), true),
        ("a member below 40%", hurt_party(0.39), many(1, 1), true),
        ("a member at 40%", hurt_party(0.40), many(1, 1), false),
        ("no hostiles", hurt_party(0.1), Vec::new(), false),
    ];
    for (name, party, hostiles, expected) in &cases {
        assert_eq!(intense_now(party, hostiles), *expected, "{name}");
    }

    // A fight that goes calm and intense again within the hold stays
    // intense the whole time. It is calm exactly the hold after the last
    // intense look.
    let looks: [(u64, bool); 4] = [(0, true), (4_000, false), (8_000, true), (12_000, false)];
    let mut until = 0;
    for (now, intense_look) in looks {
        if intense_look {
            until = held_until(now);
        }
        assert!(intense(now, until), "calm at {now} ms");
    }
    let last = 8_000;
    assert!(intense(last + INTENSE_HOLD_MS - 1, until));
    assert!(!intense(last + INTENSE_HOLD_MS, until));
    assert!(!intense(0, 0), "a fresh mind is calm");

    for (left, expected) in [(KEEP_ITEMS, false), (KEEP_ITEMS + 1, true), (0, false)] {
        assert_eq!(may_spend(left), expected, "{left} left");
    }
    probed("mind snapshot", &sim::combat::ai::probes(), 1);
    // An enemy finds an intense fight with the sides swapped. A Dark Jedi
    // who knows Force Valor casts it alone against the player and two
    // companions, and not with three allies against the player alone.
    probed(
        "enemy intense fights",
        &sim::enemy_choice_probes::intense_probes(),
        2,
    );
}

/// An item that the game's data says is equipped and activated works as
/// an energy shield does (`sim::item_uses::activated_probes`). The 2021
/// Schematic Lightsaber Mod for KOTOR 2 makes its schematics datapads that
/// the player equips in the shield slot and activates, and kjk never
/// offered to activate them. A UTI made here is such a datapad. Its base
/// item is the shields' row of a made-up `baseitems.2da` (row 46, equipped
/// on either arm, item type 20). Its Activate Item property casts a
/// `spells.2da` row that the engine does not name, with ten charges and one
/// spent a use. Read as the game reads templates, it is equipped on the
/// arms and casts that row. Worn on the right arm, it is one of the
/// character's item kinds and a carried one is not. The shield button
/// activates it with the shield's clip, spends a charge of the worn one and
/// casts its row on its wearer. No installs (proposed 2026-11-21, awaiting
/// approval).
#[test]
fn worn_items_activate() {
    use asset_odyssey::made::{Files, gff, node};
    use asset_odyssey::module::Source;
    use fmt_odyssey::ResType;
    use fmt_odyssey::gff::GffValue;
    use fmt_odyssey::twoda::TwoDa;
    use std::collections::BTreeMap;

    const TEMPLATE: &str = "schematic";
    // A row past both games' own tables, as a mod's patcher appends one.
    const ROW: u16 = 300;
    let table = |columns: &[&str], rows: Vec<Vec<&str>>| {
        let bytes = |text: &&str| text.as_bytes().to_vec();
        TwoDa {
            columns: columns.iter().map(bytes).collect(),
            row_labels: (0..rows.len())
                .map(|n| n.to_string().into_bytes())
                .collect(),
            cells: rows
                .iter()
                .map(|row| row.iter().map(bytes).collect())
                .collect(),
            column_separator: b'\t',
            row_separator: b'\t',
        }
        .write()
    };
    let blank = |rows: usize, width: usize| vec![vec!["****"; width]; rows];
    let mut baseitems = blank(46, 4);
    baseitems.push(vec!["Forearm_Bands", "0x00180", "20", "1"]);
    let mut itempropdef = blank(10, 1);
    itempropdef.push(vec!["CastSpell"]);
    let activate = node(vec![
        ("PropertyName", GffValue::Word(10)),
        ("Subtype", GffValue::Word(ROW)),
        ("CostValue", GffValue::Byte(6)),
    ]);
    let uti = gff(
        b"UTI ",
        vec![
            ("BaseItem", GffValue::Int(46)),
            ("Charges", GffValue::Byte(10)),
            ("StackSize", GffValue::Word(1)),
            ("PropertiesList", GffValue::List(vec![activate])),
        ],
    );
    let files = Files(BTreeMap::from([
        (
            "baseitems.2da".into(),
            table(
                &["label", "equipableslots", "itemtype", "stacking"],
                baseitems,
            ),
        ),
        ("itempropdef.2da".into(), table(&["label"], itempropdef)),
        (format!("{TEMPLATE}.uti"), uti),
    ]));
    // The made files, listing the one template.
    struct Listed(Files);
    impl Source for Listed {
        fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
            self.0.read(resref, restype)
        }
        fn exists(&self, resref: &str, restype: ResType) -> bool {
            self.0.exists(resref, restype)
        }
        fn names(&self, restype: ResType) -> Vec<String> {
            if restype == ResType::UTI {
                vec![TEMPLATE.into()]
            } else {
                Vec::new()
            }
        }
    }
    let (catalog, unread) = session::item_catalog(&Listed(files));
    let facts = catalog.get(TEMPLATE).expect("the datapad reads");
    let arms = 1 << sim::inventory::slots::LEFT_ARM | 1 << sim::inventory::slots::RIGHT_ARM;
    assert!(unread.is_empty(), "unread {unread:?}");
    assert_eq!(facts.slots, arms, "equipped on either arm");
    assert!(facts.shield, "the shields' item type");
    assert_eq!(facts.spell.map(|spell| spell.row), Some(ROW));
    probed("worn items", &sim::item_uses::activated_probes(facts), 4);
}

/// Item properties beyond combat (`sim::inventory::probes`): an item's
/// best bonus of a kind with its penalties, typed extras and Keen; two
/// items' scores, skills, saves, dodge defence, defence against a race and
/// a bonus feat on a sheet, held by the caps, gone when taken off; use
/// limits (a side's, K1's and TSL's "All", Proficiency All, a fitted
/// crystal's light-side limit, a race's, an ability's); a body's locked
/// slots (TSL's one-handed Kreia: both off hands neither filled nor emptied
/// by her player, her main hand as anyone's); immunity to criticals; on-hit
/// stun, a mind-immune target, death; regeneration every 6 s; a worn light
/// lasting; TSL's upgrade slots; the encodings. The sim alone, no install.
#[test]
fn item_properties() {
    probed("item properties", &sim::inventory::probes::probes(), 30);
}

/// `SwitchPlayerCharacter` (K1's Leviathan, TSL's many): `sim::switch::probes`,
/// a script switching the first seat to a companion made from its
/// template, or as the party table kept it (its body too: TSL's one-handed
/// Kreia), the seat walking it, scripts seeing it, a switch back, saves,
/// snapshots and prediction, a standing creature taken, a guest giving way;
/// a companion's body changed in the run that makes it (107PER's Kreia); a
/// companion standing in a module left, not in the party, kept by the table
/// as it stands, body and all; a companion made available by object
/// played on a creature the switch makes of it, while the script destroys
/// the standing one, and that creature gone when it is taken off the table
/// (TSL's B-4D4; added and approved 2026-11-12; its companion number is no
/// longer available before the script makes the droid available, as on
/// Telos, amended and approved 2026-11-14 for issue 396; the creature made
/// by the switch, not the standing one, as both executables make it,
/// amended 2026-11-21, awaiting approval); armour the player took
/// from a companion made from the table stays single when a script destroys
/// that companion and makes it again (added and approved 2026-11-13, issue
/// 366); a companion leading the party arrives in a module facing the
/// arrival's way (issue 412, approved 2026-11-16); the creature played
/// taken through two modules that lack its template, still played and with
/// its facts in both (TSL's B-4D4 through the docks, added 2026-11-17,
/// awaiting approval); the experience gained while switched left behind
/// when switching back (TSL's prologue, added 2026-11-24, awaiting
/// approval); a creature added by object without joining the party keeps
/// its own experience instead of inheriting the party's pool (TSL's B-4D4
/// and Bao-Dur's Remote, added 2026-12-02); the sim alone.
#[test]
fn switch_player_character() {
    probed("switch", &sim::switch::probes(), 31);
}

/// Encounters count the drivers (I31): `sim::scaling::probes`, and
/// `session::encounters::probes` (the count a plan is for reaches its
/// module); no install.
#[test]
fn encounters_count_drivers() {
    probed("scaling", &sim::scaling::probes(), 12);
    probed("encounter count", &session::encounters::probes(), 3);
}

/// A death's XP read from either game's `xptable.2da` heading, and TSL's
/// death XP as its executable works it out (`session::journal::probes`); no
/// install. The same probes also read a `global.jrl` with one bad quest name
/// and check that every quest is still read, read a quest that keeps its own
/// words in place of talk-table lines, and read KOTOR 2's global catalogue as
/// its executable does (the first row of a name decides).
#[test]
fn kill_xp_tables() {
    probed("kill xp tables", &session::journal::probes(), 6);
}

/// Minigames in co-op (`docs/MINIGAMES.md`):
/// `sim::minigame::probes`, on courses of our own: a race's run per seat
/// with its own hooks, globals and finish (the module held for the others,
/// 20 s at most), the turret's gunner per seat with its own aim and bolts,
/// fighters scaled per gunner, a gunner's own compass through its lens, a
/// course with runs and gunners encoded and stepped twice alike; no
/// install. The check that the turret's gun fires once a press of the key,
/// not a stream while it is held (`turret_fires_once_a_press`), awaits
/// approval.
#[test]
fn minigame_coop() {
    probed("minigame", &sim::minigame::probes::probes(), 16);
}

/// A swoop's sideways motion and hits as both executables have them
/// (`sim::minigame::swoop_probes`, docs/MINIGAMES.md): the drift after a
/// second of full and half steering, the walls (K1 keeps the drift, TSL
/// stops a fast one), a pad's reach counting the swoop's height, an accel
/// pad met over its drawn width (QUIRKS.md Q-0766), a buoy met only by the
/// swoop's middle; no install. The accel pad check was added on 2026-12-05
/// for https://github.com/kjk-engine/kjk/issues/1052 and approved by David
/// on 2026-12-05. Two more accel pad checks were proposed on 2026-12-05
/// and await approval. `accel_pad_sphere_set_by_script` checks that a
/// script that sets a pad's sphere turns the pad's reach off.
/// `accel_pad_old_snapshot` checks that a snapshot from before the accel
/// pad reach reads every reach as 0.
#[test]
fn minigame_swoop() {
    probed("minigame swoop", &sim::minigame::swoop_probes::probes(), 10);
}

/// The galaxy map and the game's end: `sim::galaxy::probes`, on the
/// proving ground with two seats and scripts written here: the map a script
/// shows reaches both with the planets made available and selectable, K1's
/// Yavin Station among them as its live content check makes it (TSL none),
/// and on no planet where the script asks for -1 (leaving Yavin); the
/// guest's travel and the host's to a planet not selectable run nothing,
/// the host's runs the travel script, which hears the planet;
/// `EndGame(TRUE)`, K1's argument-less `EndGame()`, and `EndGame(FALSE)`
/// without credits or an ending movie lose the game; `EndGame(FALSE)`
/// after `StartCreditSequence` or a credits-rolling ending movie shows the
/// end; the sim alone.
#[test]
fn galaxy_and_end() {
    probed("galaxy and end", &sim::galaxy::probes(), 9);
}

/// Pazaak (`docs/PAZAAK.md`): `sim::pazaak::probes`, on decks of our own:
/// the cards as `pazaakdecks.2da` and the card items write them, the wager
/// and side deck checked, the rules on tables set by hand (a bust and its
/// rescue, 20 and the ninth card standing, a tie replayed and broken, the
/// third set winning), the opponent's play, a match and its moves through
/// their bytes, and a match a script starts played to its end script (the
/// wager held while it is played, the credits settled, the result read),
/// the party's credits spent meanwhile not sparing the loss, twice alike;
/// two players' matches at once (each end script its own result, each
/// wager held on its own, in seat order), a paused match resuming where it
/// stood, a module change and an exit quitting one, and a decided one
/// settling as decided; no install.
#[test]
fn pazaak() {
    probed("pazaak", &sim::pazaak::probes::probes(), 21);
}

/// Passive feats and feat prerequisites (`combat::passive`, `levels`):
/// `sim::feats::probes`, on sheets and classes made here: two-weapon
/// fighting's penalties by tier and a balanced off hand, a double-bladed
/// weapon, Dueling's to hit and defence, the proficiency penalty and
/// Proficiency All, the equip gates, Conditioning's saves, Uncanny Dodge
/// against grenades, the skill feats, Improved and Wookiee Toughness's
/// damage reduction (K1's and TSL's), levels with Toughness (picked, its
/// earlier levels), Wookiee Toughness, Force Sensitive and an ability
/// minimum; KOTOR's feat and power charts (Force Wave needing Push and
/// Whirlwind); and on the proving ground, a companion refused armour and an
/// implant with the game's line, granted feats by `GrantFeat` (Toughness
/// for every level), then wearing the armour and taking a level whose
/// class grants Master Toughness, twice alike; no install. The
/// `same_level_picks` check was added and approved on 2026-11-12. A level
/// with two feats and two powers takes Flurry and Improved Flurry, and
/// Force Push and Force Whirlwind, in either order. A level with Whirlwind
/// alone is refused, naming Push. The `ranks_apart_from_bonuses` check was
/// added and approved on 2026-11-12. A character with
/// Gear Head and a belt that adds Repair has a Repair total with both, and
/// still buys Repair ranks up to the level + 3, because the cap counts its
/// own ranks alone. The `power_level_total` check was added on 2026-11-12
/// and was approved on 2026-11-16. A power's level is held to the character's total
/// level, so a level 8 soldier taking a first Jedi level may pick a power
/// of level 9 but not one of level 15. The `double_weapon_balanced` check
/// was proposed on 2026-11-17. A double weapon counts as its own balanced
/// off-hand weapon, so Master Two-Weapon Fighting leaves 0 to hit on the
/// main end and -2 on the off end. A quarterstaff counts as a double
/// weapon, so an untrained character takes -4 and -10. The `power_chart`
/// check was amended on 2026-12-05 (awaiting approval). A mod's power that
/// needs only Force Wound, as Force Choke does, begins a row of its own on
/// the power chart, and Force Choke stays between Force Wound and Force
/// Kill.
#[test]
fn feats() {
    probed("feats", &sim::feats::probes(), 20);
}

/// A host's save kept by a player (I31): `saves::copies::probes` (packed,
/// kept byte for byte, refused when foreign, replaced by a later copy, the
/// player's own saves untouched, two hosts of one name apart, a host's
/// copies capped, no number left refused, ids inside the folder) and
/// `saves::refusal_probes` (what refuses a save) and `saves::story_probes` (a save's story by name, its roster module, a JSON round trip, a slot write with `story.json`, a missing one read as none, a companion who joined and left keeping her items in the story, one who never joined none, an item the module lacks restored from the install's lookup, else lost, the story restored and written again equal but for what each case names as lost, spec 4c, and placements alike told apart by the story's roster, here and in a module left, when a placement is inserted before them); no install.
#[test]
fn save_copy_round_trip() {
    probed("save copies", &saves::copies::probes(), 12);
    probed("save refusals", &saves::refusal_probes(), 14);
    probed("save story", &saves::story_probes(), 15);
}

/// The save editor's ground (`edit::probes::all`, approved 2026-11-04) and
/// the app's model on it (`save_editor::probes::all`): what docs/TESTS.md's
/// row lists. Only with `--features editor` (editor.yml), so the engine's
/// own runs neither build nor run it.
#[cfg(feature = "editor")]
#[test]
fn save_edits() {
    probed("save edits", &edit::probes::all(), 31);
    probed("save editor", &save_editor::probes::all(), 0);
}

/// The saves' safety net (`saves::safety_probes`): the meta's new fields
/// and an older meta, a damaged save listed and refused, one without a hash
/// trusted, autosaves rotating (each game's in its own slots), the backup before a new release, a failed
/// write leaving nothing, a refusal naming the build that made the save;
/// and the release gate's corpus (`saves::corpus_probes`): a slot folder read
/// back whole and a damaged one refused, the corpus's slots found by release,
/// a current save passing, one older than a fake `breaking` entry expected
/// (and failing without the entry or when its story restore lost something), the table printed, a slot written only under a plain name, a panicking save a FAIL row among the others; no install.
#[test]
fn save_safety() {
    probed("save safety", &saves::safety_probes(), 13);
    probed("save corpus", &saves::corpus_probes(), 7);
}

/// What a start reads from the saves' folder (`saves::startup_probes`,
/// issue 279). A note of what was played that was cut short, or holds a
/// value of the wrong type, reads as nothing and is kept aside as
/// `played.json.bad`. The note and the release stamp are written without
/// leaving a temporary file. A folder with a cut meta, a cut story and a
/// damaged release stamp still lists its good save and takes its backup.
/// No install is needed.
#[test]
fn startup_files() {
    probed("startup files", &saves::startup_probes(), 4);
}

/// A playthrough checkpoint written as a player's save
/// (`saves::checkpoint_probes`, proposed 2026-11-18). A checkpoint made on
/// the proving ground with the player immortal and dealing ten times the
/// damage is written as a save. The save reads back whole with neither
/// flag on its player and nothing else changed, the world loaded from it
/// has neither flag, and the checkpoint's own bytes still carry both. No
/// install is needed.
#[test]
fn checkpoint_saves_without_test_aids() {
    probed("checkpoint saves", &saves::checkpoint_probes(), 3);
}

/// The flight recorder's file (`sim::flight::probes`): the pinned run kept
/// by a recorder and the flight side by side replays alike, a file cut
/// anywhere in its last chunk or bent there keeps the whole chunks, an
/// empty one is refused, and a replay may skip the data check; no install.
#[test]
fn flight_recorder() {
    probed("flight", &sim::flight::probes(), 6);
}

/// A save copy in parts on the wire (I30 P17):
/// `net::session::probes::copy_probes`, split, coded, decoded and joined
/// again, a cut copy and a part out of turn dropped, malformed parts
/// refused, the host's caps.
#[test]
fn save_copy_parts() {
    probed(
        "save copy parts",
        &net_checks(net::session::probes::copy_probes()),
        5,
    );
}

/// The co-op lobby on the wire (`net::session::lobby_probes`): each lobby
/// message read back, guests joining into the lobby, their requests, a
/// guest seeing its own slot change, Start before the welcome, a guest
/// leaving, the host closing the lobby, another build refused, a guest who
/// asked before the lobby opened, and a host without a lobby welcoming at
/// once.
#[test]
fn coop_lobby_wire() {
    probed(
        "lobby wire",
        &net_checks(net::session::lobby_probes::probes()),
        16,
    );
}

/// A check named `name` as `probed` takes it: what was `seen`, as passing
/// or not.
fn judged(name: String, seen: String, pass: bool) -> (String, Result<String, String>) {
    (name, if pass { Ok(seen) } else { Err(seen) })
}

/// `net::probes`' checks as `probed` takes them.
fn net_checks(probes: net::probes::Probes) -> Vec<(String, Result<String, String>)> {
    probes
        .list
        .into_iter()
        .map(|probe| {
            let seen = format!("{} ({})", probe.expect, probe.detail);
            judged(probe.name, seen, probe.pass)
        })
        .collect()
}

/// The network core (`kjk net probes`): `net::probes::groups` all pass,
/// in virtual time over a `SimNet` from fixed seeds: varints and every
/// packet kind; reliable delivery in order exactly once through loss,
/// duplication and reordering; the RTT estimate; the handshake's accept
/// and refusals; netem's conditions; the link's limits and hostile
/// peers; loopback; the same seed the same bytes; a million corrupted
/// packets with no panic. The check "handshake: a timeout says whether the
/// host answered" was added and approved on 2026-11-12 (issue 340). A join
/// no host answers times out with the host never heard. A join whose host
/// challenges and never accepts times out with the host heard. The check
/// "actions: held until the host hears the player loaded" was added on
/// 2026-11-26. A real client holds an action made before the host heard it
/// loaded the world the action names, and sends it right after. The check
/// "actions: taken again after an abandoned install" was proposed on
/// 2026-12-05 for https://github.com/kjk-engine/kjk/issues/1054 and
/// approved by David on 2026-12-05. An action made after the host abandons
/// an install, as it does when the module fails to load, reaches the host.
#[test]
fn net_core() {
    for (name, run) in net::probes::groups() {
        probed(name, &net_checks(run()), 1);
    }
}

/// The snapshot codec (`kjk net codec`, no install): known answers on
/// made-up parts; the pinned determinism run with 1, 2 and 4 seats, every
/// snapshot rebuilt exactly from a keyframe and from each baseline up to
/// the client ring's depth back, a host's and a client's rings over a link
/// losing 5% and 6 snapshots each way rebuilding nothing wrong; and
/// corrupted frames of the 4-seat run never panicking or rebuilding
/// another snapshot. (`kjk net codec` adds 8 seats and KOTOR's walk.)
#[test]
fn net_codec() {
    use net::codec::{CLIENT_RING, probes};
    let synthetic = probes::synthetic();
    let checks: Vec<(String, Result<String, String>)> = synthetic
        .0
        .into_iter()
        .map(|probe| {
            let seen = format!("{} ({})", probe.found, probe.expect);
            judged(probe.name, seen, probe.pass)
        })
        .collect();
    probed("codec synthetic", &checks, 5);
    let runs: Vec<probes::Recorded> = std::thread::scope(|scope| {
        [1, 2, 4]
            .map(|seats| scope.spawn(move || probes::determinism_run(seats, PINNED_TICKS)))
            .into_iter()
            .map(|run| run.join().expect("a determinism run finishes"))
            .collect()
    });
    // Each run's rebuilds and session on a thread, the corruptions on one
    // of their own: they are the long parts.
    let checks: Vec<(String, Result<String, String>)> = std::thread::scope(|scope| {
        let mut handles: Vec<_> = runs
            .iter()
            .map(|run| {
                scope.spawn(move || {
                    let exact = probes::exactness(run, CLIENT_RING);
                    let session = probes::session(run, 5, 6, 1);
                    vec![
                        judged(
                            format!("{} rebuilt exactly", run.name),
                            format!("{} of {}, {:?}", exact.exact, exact.total, exact.failures),
                            exact.exact == exact.total && exact.total > 0,
                        ),
                        judged(
                            format!("{} session", run.name),
                            format!(
                                "{} sent, {} rebuilt, {} refused, wrong {:?}",
                                session.sent, session.rebuilt, session.refused, session.wrong
                            ),
                            session.wrong.is_empty() && session.rebuilt > 0,
                        ),
                    ]
                })
            })
            .collect();
        let four = &runs[2];
        handles.push(scope.spawn(move || {
            let mutations = probes::mutations(four, 200_000, 4);
            vec![judged(
                format!("{} corrupt frames", four.name),
                format!(
                    "{} tried, {} panics, {} accepted not the original",
                    mutations.tried, mutations.panics, mutations.accepted_wrong
                ),
                mutations.tried > 0 && mutations.panics == 0 && mutations.accepted_wrong == 0,
            )]
        }));
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("a codec check finishes"))
            .collect()
    });
    probed("codec runs", &checks, 7);
}

/// The sessions with tests of their own (`net_sessions` plays the rest).
const OWN_SESSION_TESTS: [&str; 7] = [
    "hold",
    "reload",
    "lan_every_snapshot",
    "wan_rewinds_on_a_thread",
    "lan_rewinds_on_a_thread",
    "hold_rewinds_on_a_thread",
    "lan_rewind_threads_die",
];

/// Whole sessions (`kjk net session`, no install): the determinism world's
/// `lan`, `wan`, a one-minute `soak`, `hostile`, `reconnect`, `restart`,
/// `save_copy`, `vpn_hamachi`, and `late_game_3p` (`hold`, `reload` and the
/// rewinds' are their own tests) played over a `SimNet`, every binding check
/// passing; and a million corrupted session encodings through their decoders,
/// none panicking.
#[test]
fn net_sessions() {
    use net::session::sessions;
    let played: Vec<sessions::Session> = sessions::determinism(1)
        .into_iter()
        .filter(|session| !OWN_SESSION_TESTS.contains(&session.setup.name.as_str()))
        .collect();
    assert_eq!(played.len(), 9, "sessions went missing");
    std::thread::scope(|scope| {
        let handles: Vec<_> = played
            .into_iter()
            .map(|session| scope.spawn(move || session_checks(session)))
            .collect();
        for handle in handles {
            handle.join().expect("a session passes");
        }
    });
    let mutations = net::session::probes::decoder_mutations(1_000_000, 5);
    assert_eq!(mutations.tried, 1_000_000, "corrupted encodings tried");
    assert_eq!(mutations.panics, 0, "corrupted encodings that panicked");
}

/// A joined player's rewinds (issue 229, added 2026-11-09): the sessions
/// that make them on a thread beside the frames, as the game does (on a
/// clean link, over `wan`'s, through a 6 s hold, and with the threads
/// dying mid-session, going on in the caller), and from every snapshot,
/// as before;
/// every binding check passing, each client rewinding and none failing
/// to restore, and no own-avatar mismatch of an own command on the clean
/// links (`prediction`). The rewinds on a thread land whenever the thread
/// is done in wall time, so those sessions are not the same twice; their
/// checks are.
#[test]
fn net_rewinds() {
    use net::session::sessions;
    let played: Vec<sessions::Session> = sessions::determinism(1)
        .into_iter()
        .filter(|session| OWN_SESSION_TESTS[2..].contains(&session.setup.name.as_str()))
        .collect();
    assert_eq!(played.len(), 5, "sessions went missing");
    for session in played {
        let (report, checks) = session_checks(session);
        for client in &report.clients {
            assert!(
                client.stats.rewinds_beside > 0 && client.stats.rewinds_failed == 0,
                "every client rewinds while its frames go on, none failing: {} beside, {} failed",
                client.stats.rewinds_beside,
                client.stats.rewinds_failed
            );
        }
        assert!(
            checks.iter().any(|name| name.ends_with("rewinds")),
            "the rewinds are checked"
        );
    }
}

/// `session` played over a `SimNet`; every binding check of it passes
/// (`net::session::sessions::checks`). Its report and checks' names.
fn session_checks(
    mut session: net::session::sessions::Session,
) -> (net::session::probes::Report, Vec<String>) {
    let name = session.setup.name.clone();
    let report = session.run();
    let checks = net::session::sessions::checks(&report, session.expect);
    for check in &checks {
        let mark = match (check.pass, check.binding) {
            (true, _) => "ok  ",
            (false, true) => "FAIL",
            (false, false) => "note",
        };
        println!("{mark} {name} {}: {}", check.name, check.detail);
    }
    let failed: Vec<&str> = checks
        .iter()
        .filter(|check| check.failed())
        .map(|check| check.name.as_str())
        .collect();
    assert!(failed.is_empty(), "{name} session: failed {failed:?}");
    (report, checks.into_iter().map(|check| check.name).collect())
}

/// The determinism world's session `name` (`kjk net session --only
/// name`), `session_checks`.
fn session_passes(name: &str) -> (net::session::probes::Report, Vec<String>) {
    let session = net::session::sessions::determinism(0)
        .into_iter()
        .find(|session| session.setup.name == name)
        .unwrap_or_else(|| panic!("no {name} session"));
    session_checks(session)
}

/// The party's fall reloads in place (I30 P13): the lan session, the host
/// keeping its world at 4 s and reloading it at 7 s; every client takes it
/// whole and plays on, exact and predicted, its clocks settled.
#[test]
fn reload_in_place() {
    let (report, names) = session_passes("reload");
    assert_eq!(report.reloads, 1, "one reload");
    for index in 0..report.clients.len() {
        let installs = format!("client {index} installs");
        assert!(names.contains(&installs), "no check: {installs}");
    }
}

/// The host holds its world (a movie, a break) 6 s, past the link's
/// timeout, and resumes: every client is held, stays connected and starts
/// again, exact and predicted, its clocks settled.
#[test]
fn hold_and_resume() {
    let (report, names) = session_passes("hold");
    for index in 0..report.clients.len() {
        let held = format!("client {index} held and started again");
        assert!(names.contains(&held), "no check: {held}");
    }
}

/// `SimWorld::restore_from` reuses the ECS world across snapshots (same level,
/// cross-level, entity spawns/despawns, and benched/away avatars) and steps
/// identically to a fresh `SimWorld::from_snapshot`.
#[test]
fn restore_from_matches_from_snapshot() {
    let setup = sim::determinism::Setup::pinned();
    let arena = sim::Level::arena();
    let proving = sim::determinism::proving_ground();
    let mut live = sim::SimWorld::new(setup.world, arena.clone()).expect("arena world");

    let step_firing = |world: &mut sim::SimWorld, count: u64| {
        let from = world.snapshot().tick;
        for tick in from + 1..=from + count {
            let mut input = sim::TickInput::default();
            for seat in 0..4 {
                input.insert(
                    sim::Seat(seat),
                    sim::Command {
                        angles: sim::moves::view_angles(
                            0.0,
                            ((tick + u64::from(seat) * 19) % 360) as f32,
                        ),
                        forward: if tick % 3 == 0 { 127 } else { -64 },
                        buttons: if tick % 2 == 0 {
                            sim::buttons::ATTACK
                        } else {
                            0
                        },
                        ..sim::Command::default()
                    },
                );
            }
            sim::step(
                world,
                tick,
                &input,
                setup.rate.msec(tick),
                sim::StepReason::Authority,
            );
        }
    };

    step_firing(&mut live, 60);
    let snap_arena = live.snapshot();

    step_firing(&mut live, 30);
    live.install(proving.clone(), None).expect("proving ground");
    step_firing(&mut live, 60);
    let snap_proving_early = live.snapshot();

    step_firing(&mut live, 40);
    let snap_proving_late = live.snapshot();

    // Build a TSL module variant containing a placed Creature so seat 1 can
    // drive it and leave seat 1's own avatar benched + away.
    let mut tsl_builder = collision::LevelBuilder::new();
    let floor = collision::Tag::level(collision::Contents::SOLID, 1);
    tsl_builder.triangle(
        [[-12.0, -12.0, 0.0], [12.0, -12.0, 0.0], [12.0, 12.0, 0.0]],
        floor,
    );
    tsl_builder.triangle(
        [[-12.0, -12.0, 0.0], [12.0, 12.0, 0.0], [-12.0, 12.0, 0.0]],
        floor,
    );
    let mut tsl_module = (**proving.module().expect("proving module")).clone();
    tsl_module.game = "tsl".into();
    tsl_module.name = "proving_tsl".into();
    tsl_module.area = "proving_tsl".into();
    tsl_module.entry.position = [0.0, 0.0, 0.0];
    let mut creature = match &tsl_module.placements[0] {
        sim::module::Placement::Own(gate) => gate.clone(),
        _ => panic!("proving_ground first placement"),
    };
    creature.kind = sim::module::ObjectKind::Creature;
    creature.tag = "companion_standin".into();
    creature.opens = sim::module::Opens::Never;
    creature.position = [0.0, 2.0, 0.0];
    creature.sheet = Some(sim::combat::Sheet::dev_soldier());
    tsl_module.placements = vec![sim::module::Placement::Own(creature)];
    let tsl_proving = sim::Level::new(
        "proving_tsl",
        std::sync::Arc::new(tsl_builder.build()),
        std::sync::Arc::new(sim::motion::AnimTable::stand_in()),
    )
    .with_module(tsl_module);

    live.install(tsl_proving.clone(), None)
        .expect("tsl proving");
    step_firing(&mut live, 20);
    let snap_tsl = live.snapshot();

    let mut snap_benched = snap_tsl.clone();
    if let Some(entity) = snap_benched.entities.iter_mut().find(|entity| {
        matches!(
            entity.kind,
            sim::Kind::Object(sim::module::ObjectKind::Creature, _)
        ) && entity.fighter.is_some()
    }) {
        entity.fighter.as_mut().expect("fighter").mind.driver = Some(sim::Seat(1));
    }
    assert!(
        snap_benched
            .entities
            .iter()
            .any(|entity| snap_benched.away(entity)),
        "snapshot should exercise a benched/away avatar"
    );

    let cases: [(&str, &sim::Snapshot, &sim::Level); 5] = [
        ("same_level_proving", &snap_proving_early, &proving),
        ("same_level_proving_late", &snap_proving_late, &proving),
        ("tsl_benched_away", &snap_benched, &tsl_proving),
        ("unbench_tsl", &snap_tsl, &tsl_proving),
        ("cross_level_arena", &snap_arena, &arena),
    ];

    for (label, target, level) in cases {
        live.restore_from(target, level)
            .unwrap_or_else(|error| panic!("{label}: restore_from failed: {error}"));
        let mut fresh = sim::SimWorld::from_snapshot(target, level.clone())
            .unwrap_or_else(|error| panic!("{label}: from_snapshot failed: {error}"));
        assert_eq!(
            live.snapshot().hash(),
            fresh.snapshot().hash(),
            "{label}: immediate snapshot mismatch"
        );
        for n in 1..=40 {
            step_firing(&mut live, 1);
            step_firing(&mut fresh, 1);
            assert_eq!(
                live.snapshot().hash(),
                fresh.snapshot().hash(),
                "{label}: hash diverged at step {n}"
            );
        }
    }

    // Phase 2B.3: `restore_from` replaces mod component tables rather than
    // merging into them, so rows written after the target snapshot disappear.
    let mut comp_hooks = sim::hooks::Hooks::default();
    comp_hooks.components.push(sim::hooks::ComponentDescriptor {
        mod_id: "rewind-test".into(),
        component_id: "mark".into(),
        size: sim::hooks::ComponentSize::Fixed(4),
        sync: sim::hooks::ComponentSync::AllPeers,
        mod_index: 0,
        local_index: 0,
    });
    live.restore_from(&snap_arena, &arena)
        .expect("restore arena");
    live.set_hooks(comp_hooks);
    let first_id = snap_arena.entities[0].id;
    let second_id = snap_arena.entities[1].id;
    live.mod_components_mut()
        .set(0, first_id, 0x11223344u32.to_le_bytes().to_vec());
    let snap_with_first = live.snapshot();
    live.mod_components_mut()
        .set(0, second_id, 0x55667788u32.to_le_bytes().to_vec());
    live.restore_from(&snap_with_first, &arena)
        .expect("rewind to snap_with_first");
    assert_eq!(
        live.snapshot().mod_components,
        snap_with_first.mod_components,
        "restore_from must replace mod component tables without keeping stale rows"
    );
    assert!(
        live.mod_components().get(0, second_id).is_none(),
        "stale row on second_id must be cleared on rewind"
    );
}

/// Phase 1 bandwidth and single-MTU framing budget: in 3-player co-op fight
/// (`seats: 3, wanderers: 4`) downlink stays at or below 20 KB/s, in 3-player
/// idle (`wanderers: 0`) at or below 4 KB/s, and over 95% of snapshot frames
/// fit in a single MTU datagram.
#[test]
fn net_bandwidth_budget() {
    use net::session::probes;
    use net::session::sessions;
    let lan = sessions::determinism(1)
        .into_iter()
        .find(|session| session.setup.name == "lan")
        .expect("lan setup")
        .setup;

    let pinned = sim::determinism::Setup::pinned();
    let fight_world = sim::determinism::Setup {
        world: sim::WorldConfig {
            seats: 3,
            wanderers: 4,
            ..pinned.world
        },
        ..pinned
    };
    let fight_setup = probes::Setup {
        name: "fight_budget".into(),
        seconds: 15,
        ..lan.clone()
    };
    let mut fight = probes::Determinism::new(u64::MAX)
        .in_ground()
        .with_setup(fight_world);
    let fight_report = probes::run(&mut fight, &fight_setup);
    let fight_checks = sessions::checks(&fight_report, sessions::Expect::Clean);
    let fight_failed: Vec<&str> = fight_checks
        .iter()
        .filter(|check| check.failed())
        .map(|check| check.name.as_str())
        .collect();
    assert!(
        fight_failed.is_empty(),
        "fight session failed: {fight_failed:?}"
    );
    for (i, client) in fight_report.clients.iter().enumerate() {
        println!(
            "fight client {i}: down={:.1} B/s, up={:.1} B/s",
            client.down_bps, client.up_bps
        );
    }
    for conn in &fight_report.server.connections {
        let single_mtu = conn.stats.snapshots.saturating_sub(conn.stats.fragments);
        let ratio = single_mtu as f64 / conn.stats.snapshots.max(1) as f64;
        println!(
            "fight seat {}: snapshots={}, keyframes={}, fragments={}, single_mtu_ratio={:.4}",
            conn.seat.0, conn.stats.snapshots, conn.stats.keyframes, conn.stats.fragments, ratio
        );
    }
    let idle_world = sim::determinism::Setup {
        world: sim::WorldConfig {
            seats: 3,
            wanderers: 0,
            ..pinned.world
        },
        ..pinned
    };
    let idle_setup = probes::Setup {
        name: "idle_budget".into(),
        seconds: 10,
        ..lan
    };
    let mut idle = probes::Determinism::new(u64::MAX)
        .in_ground()
        .idle()
        .with_setup(idle_world);
    let idle_report = probes::run(&mut idle, &idle_setup);
    for (i, client) in idle_report.clients.iter().enumerate() {
        println!(
            "idle client {i}: down={:.1} B/s, up={:.1} B/s",
            client.down_bps, client.up_bps
        );
    }
    for conn in &idle_report.server.connections {
        let single_mtu = conn.stats.snapshots.saturating_sub(conn.stats.fragments);
        let ratio = single_mtu as f64 / conn.stats.snapshots.max(1) as f64;
        println!(
            "idle seat {}: snapshots={}, keyframes={}, fragments={}, single_mtu_ratio={:.4}",
            conn.seat.0, conn.stats.snapshots, conn.stats.keyframes, conn.stats.fragments, ratio
        );
        assert!(
            ratio > 0.95,
            "idle seat {} single-MTU ratio {:.3} <= 0.95",
            conn.seat.0,
            ratio
        );
    }
    for (i, client) in fight_report.clients.iter().enumerate() {
        assert!(
            client.down_bps <= 20_000.0,
            "fight client {i} downlink {:.1} B/s exceeds 20 KB/s budget",
            client.down_bps
        );
    }
    for conn in &fight_report.server.connections {
        let single_mtu = conn.stats.snapshots.saturating_sub(conn.stats.fragments);
        let ratio = single_mtu as f64 / conn.stats.snapshots.max(1) as f64;
        assert!(
            ratio > 0.95,
            "fight seat {} single-MTU ratio {:.3} <= 0.95 ({} fragments / {} snapshots)",
            conn.seat.0,
            ratio,
            conn.stats.fragments,
            conn.stats.snapshots
        );
    }
    for (i, client) in idle_report.clients.iter().enumerate() {
        assert!(
            client.down_bps <= 4_000.0,
            "idle client {i} downlink {:.1} B/s exceeds 4 KB/s budget",
            client.down_bps
        );
    }
}

/// Phase 3A/3B 64-player battle test: 64 avatars on `proving_ground` for 10s,
/// asserting all 64 join, stay connected, stay within ring limits, rebuild valid
/// snapshots, and stay within downlink budget.
#[test]
fn session_64p_battle() {
    use net::session::probes;
    use net::session::sessions;
    let lan = sessions::determinism(1)
        .into_iter()
        .find(|session| session.setup.name == "lan")
        .expect("lan setup")
        .setup;

    let pinned = sim::determinism::Setup::pinned();
    let world = sim::determinism::Setup {
        world: sim::WorldConfig {
            seats: 64,
            wanderers: 0,
            guests: sim::Guests::Avatars,
            ..pinned.world
        },
        ..pinned
    };
    let clients: Vec<probes::Joiner> = (0..64)
        .map(|i| probes::Joiner {
            at_us: (i as u64) * 35_000,
            frame_us: 16_667,
            plan_us: 100_000,
        })
        .collect();
    let setup = probes::Setup {
        name: "battle_64p".into(),
        clients,
        seconds: 10,
        every: 4,
        load_wait_us: 8_000_000,
        ..lan
    };
    let mut scenario = probes::Determinism::new(u64::MAX)
        .in_ground()
        .with_setup(world);
    let report = probes::run(&mut scenario, &setup);

    let connected = report
        .clients
        .iter()
        .filter(|c| c.seat.is_some() && c.ended.is_none())
        .count();
    let check_failures: u64 = report.clients.iter().map(|c| c.stats.check_failures).sum();
    let rebuilt: u64 = report.clients.iter().map(|c| c.stats.rebuilt).sum();
    let down_mean_kbps = report.clients.iter().map(|c| c.down_bps).sum::<f64>()
        / report.clients.len().max(1) as f64
        / 1024.0;
    let down_max_kbps = report
        .clients
        .iter()
        .map(|c| c.down_bps / 1024.0)
        .fold(0.0f64, f64::max);
    let snaps: u64 = report
        .server
        .connections
        .iter()
        .map(|c| c.stats.snapshots)
        .sum();
    let frags: u64 = report
        .server
        .connections
        .iter()
        .map(|c| c.stats.fragments)
        .sum();
    let single_mtu = if snaps > 0 {
        snaps.saturating_sub(frags) as f64 / snaps as f64
    } else {
        1.0
    };
    println!(
        "battle_64p: connected={connected}/64 rebuilt={rebuilt} check_failures={check_failures} down_mean={down_mean_kbps:.2}KB/s down_max={down_max_kbps:.2}KB/s single_mtu={single_mtu:.4}"
    );
    assert_eq!(connected, 64, "all 64 clients stay connected");
    assert_eq!(check_failures, 0, "all rebuilt snapshots pass check");
    assert!(rebuilt > 0, "clients rebuilt snapshots");
    assert!(
        down_max_kbps <= 45.0,
        "max client downlink {down_max_kbps:.2} KB/s exceeds 45 KB/s budget"
    );
    assert!(
        single_mtu >= 0.90,
        "single-MTU ratio {single_mtu:.4} below 0.90"
    );
    assert!(
        report
            .server
            .connections
            .iter()
            .all(|_| report.server.ring <= 256),
        "host ring bounded: {}",
        report.server.ring
    );
}

/// Character creation (`sim::creation`): scores bought with 30 points from 8
/// (a raise costing the score's modifier, 1 to 3, up to 18); the first
/// level a level of the class taken from nothing (the hit die and CON, the
/// class's rows, the feat it grants, the feat picked or the game's, the
/// ranks bought, four times a level's points), nothing worn or held,
/// neutral; refused past the points, the ranks' points or cap, a feat's
/// need or one pick too many; TSL's player feats granted besides; a build's
/// planned level-up picks before the class's; a seat's player made so (its
/// sheet, full hit points, its career in the snapshot, its persona);
/// scores starting at the class's recommended ones, as a mod's classes.2da
/// may set them, are taken (added and approved 2026-11-13, issue 370);
/// `sim::player_probes`, no install.
#[test]
fn player_creation() {
    probed("creation", &sim::player_probes::creation(), 13);
}

/// TSL's player's level as the scripts read it (`G_PC_LEVEL`, set by the
/// XP the party gains) and `AddMultiClass` on a player (the class taken up
/// unlevelled, the party given its next level's XP); `sim::player_probes`,
/// no install.
#[test]
fn player_levels_told() {
    probed("levels told", &sim::player_probes::levels_told(), 1);
    probed(
        "multiclass outside the party",
        &sim::player_probes::multiclass_outside_party(),
        2,
    );
}

/// A class `AddMultiClass` gives is a script's second class at once, before
/// its first level (both games' `GetClassByPosition`), and what a script
/// delays after it shows the upgrade bench waits until the bench closes, as
/// both games pause under it; `sim::player_probes`, no install (approved
/// 2026-11-12).
#[test]
fn multiclass_and_bench_scripts() {
    probed("class at once", &sim::player_probes::class_at_once(), 1);
    probed("bench holds", &sim::player_probes::bench_holds(), 1);
}

/// The scripts read a player's persona of its own character (`GetGender`,
/// `GetName`, `GetAppearanceType` of `GetFirstPC()`): a woman's and a man's,
/// and a player with none (male, no name); a snapshot and a world made from
/// it keep the persona. `sim::player_probes`, no install.
#[test]
fn player_persona_scripts() {
    probed("persona", &sim::player_probes::persona_scripts(), 4);
}

/// A player's body is dressed by the body armour it wears
/// (`sim::persona::dressed`): its underclothes, a robe put on, taken off
/// (`sim::player_probes`). With a K1 install (else that part is skipped),
/// `appearance.2da` dresses K1's player bodies so: a man's scout build
/// (row 137) `pmbam` in `pmbama01` bare and `pmbbm` in `pmbbm01` in the
/// Endar Spire's clothes (`g_a_clothes01`), a woman's (row 92) `pfbam`
/// and `pfbbm`.
#[test]
fn body_dressed_by_armour() {
    probed("dressing", &sim::player_probes::dressing(), 4);
    let discovery = discovery();
    if discovery.get(vfs::Game::Kotor1).is_none() {
        println!("K1's bodies skipped: no KOTOR install (set KJK_KOTOR1 in .env)");
        return;
    }
    let source = module_source(&discovery, vfs::Game::Kotor1, "end_m01aa").expect("it opens");
    let mut tables = asset_odyssey::tables::Tables::default();
    let mut look = |appearance: u32, armour: Option<&str>| {
        let look = asset_odyssey::creature::resolve_appearance(
            &source,
            appearance,
            armour.map(str::to_string),
            &mut tables,
        )
        .expect("the appearance resolves");
        (look.body, look.body_texture)
    };
    let seen = [
        look(137, None),
        look(137, Some("g_a_clothes01")),
        look(92, None),
        look(92, Some("g_a_clothes01")),
    ];
    println!("K1's bodies: {seen:?}");
    let named = |body: &str, texture: &str| (body.to_string(), Some(texture.to_string()));
    assert_eq!(
        seen,
        [
            named("pmbam", "pmbama01"),
            named("pmbbm", "pmbbm01"),
            named("pfbam", "pfbama01"),
            named("pfbbm", "pfbbm01"),
        ]
    );
}

/// A body armour dresses its wearer by its base item's `bodyvar`
/// (`baseitems.2da`), as both games' executables set an item's body
/// variation when they load it. The UTI's own `BodyVariation` field is never
/// read. Mods fill that field with anything: Solomon's Revenge's Jedi robes
/// carry 50 to 64, and kjk drew them in the wearer's unarmoured body. With
/// a K1 install (else skipped): a man's scout build (row 137) in the Endar
/// Spire's clothes (`g_a_clothes01`, base item 85, `B`) whose field says 50
/// wears `pmbbm`, and in a Jedi robe (`g_a_jedirobe01`, base item 35, `I`)
/// whose field says 1 wears `pmbim` (proposed and approved
/// 2026-11-12).
#[test]
fn armour_body_from_base_item() {
    use asset_odyssey::module::Source;
    use fmt_odyssey::ResType;
    use fmt_odyssey::gff::{Gff, GffValue};

    /// The install with one UTI's `BodyVariation` changed.
    struct Changed<'s> {
        install: &'s dyn Source,
        item: &'s str,
        bytes: Vec<u8>,
    }
    impl Source for Changed<'_> {
        fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
            if restype == ResType::UTI && resref.eq_ignore_ascii_case(self.item) {
                return Some(self.bytes.clone());
            }
            self.install.read(resref, restype)
        }
        fn exists(&self, resref: &str, restype: ResType) -> bool {
            self.install.exists(resref, restype)
        }
        fn door_tag_from_git(&self) -> bool {
            self.install.door_tag_from_git()
        }
    }

    let discovery = discovery();
    if discovery.get(vfs::Game::Kotor1).is_none() {
        println!("K1's armour skipped: no KOTOR install (set KJK_KOTOR1 in .env)");
        return;
    }
    let install = module_source(&discovery, vfs::Game::Kotor1, "end_m01aa").expect("it opens");
    for (item, field, body) in [
        ("g_a_clothes01", 50, "pmbbm"),
        ("g_a_jedirobe01", 1, "pmbim"),
    ] {
        let bytes = install.read(item, ResType::UTI).expect("the item is there");
        let mut uti = Gff::parse(&bytes).expect("the item reads");
        let variation = (uti.root.fields.iter_mut())
            .find(|field| field.label == b"BodyVariation")
            .expect("the item has the field");
        variation.value = GffValue::Byte(field);
        let changed = Changed {
            install: &install,
            item,
            bytes: uti.write(),
        };
        let look = asset_odyssey::creature::resolve_appearance(
            &changed,
            137,
            Some(item.to_string()),
            &mut asset_odyssey::tables::Tables::default(),
        )
        .expect("the appearance resolves");
        assert_eq!(look.body, body, "{item} with BodyVariation {field}");
    }
}

/// KOTOR 2's armour dresses its wearer in the body of its base item's
/// letter, and KOTOR 2's executable reads letters up to Z. GitHub issue 368
/// reported Zeison Sha armour and Jedi robes drawn as the wearer's
/// underwear, because kjk read only letters A to J, as KOTOR 1's
/// executable does. With a TSL install (else skipped), a man's medium body
/// (row 137) wears these bodies. The flight suit (`a_light_11`, letter K)
/// wears `pmbkm`. Zeison Sha armour (`a_robe_06`, letter M) wears `pmbmm`.
/// A Jedi Knight robe (`a_robe_x01`) and a Jedi Master robe (`a_robe_05`),
/// both letter N, wear `pmbnm`. A Jedi robe (`a_robe_02`, letter I) still
/// wears `pmbim` (proposed and approved 2026-11-13, issue 368).
#[test]
fn tsl_armour_body_letters() {
    let discovery = discovery();
    if discovery.get(vfs::Game::Kotor2).is_none() {
        println!("TSL's armour skipped: no KOTOR 2 install (set KJK_KOTOR2 in .env)");
        return;
    }
    let install = module_source(&discovery, vfs::Game::Kotor2, "152har").expect("it opens");
    let mut tables = asset_odyssey::tables::Tables::default();
    for (item, body) in [
        ("a_light_11", "pmbkm"),
        ("a_robe_06", "pmbmm"),
        ("a_robe_x01", "pmbnm"),
        ("a_robe_05", "pmbnm"),
        ("a_robe_02", "pmbim"),
    ] {
        let look = asset_odyssey::creature::resolve_appearance(
            &install,
            137,
            Some(item.to_string()),
            &mut tables,
        )
        .expect("the appearance resolves");
        assert_eq!(look.body, body, "{item}");
    }
}

/// A cell of KOTOR 2's `appearance.2da` that reads `&` and a row number
/// draws that row instead, wearing the same armour. GitHub issue 584
/// reported the Handmaiden drawn in her own clothes with nothing on. Her
/// row (454) draws her clothes and sends every other letter to row 638,
/// which has a head. With a TSL install (else skipped), she wears these
/// bodies. With nothing on she wears `p_handmaidenba` from row 638. In the
/// basic clothes (`g_a_clothes01`, letter B) she wears her own clothes,
/// `p_handmaidenbb` (and dark-side row 669 wears `p_handmaidenbd`), because
/// row 638's `modelb` redirects back to 454. In a Jedi robe (`a_robe_02`,
/// letter I) she wears row 638's `pfbim`. In a Master robe (`a_robe_x01`,
/// letter N) row 638's `modeln` is a plain model (`pfbnm`), so both row 454
/// and row 669 follow `modela = &638` and wear `pfbnm`.
#[test]
fn tsl_appearance_redirects() {
    let discovery = discovery();
    if discovery.get(vfs::Game::Kotor2).is_none() {
        println!("TSL's redirects skipped: no KOTOR 2 install (set KJK_KOTOR2 in .env)");
        return;
    }
    let install = module_source(&discovery, vfs::Game::Kotor2, "152har").expect("it opens");
    let mut tables = asset_odyssey::tables::Tables::default();
    for (start, item, appearance, body) in [
        (454, None, 638, "p_handmaidenba"),
        (454, Some("g_a_clothes01"), 454, "p_handmaidenbb"),
        (454, Some("a_robe_02"), 638, "pfbim"),
        (454, Some("a_robe_x01"), 638, "pfbnm"),
        (669, Some("g_a_clothes01"), 669, "p_handmaidenbd"),
        (669, Some("a_robe_x01"), 638, "pfbnm"),
    ] {
        let look = asset_odyssey::creature::resolve_appearance(
            &install,
            start,
            item.map(str::to_string),
            &mut tables,
        )
        .expect("the appearance resolves");
        assert_eq!(
            (look.appearance, look.body.as_str()),
            (appearance, body),
            "row {start} + {item:?}"
        );
    }
}

/// KOTOR 2 reads a `&` cell of `appearance.2da` only when an item goes into
/// the body slot or comes out of it. A creature made with nothing on its
/// body keeps its own row. A Discord report showed the two Handmaidens who
/// meet Bao-Dur outside the Telos academy (`p_handmaiden001` and
/// `p_handmaiden002` in 261tel) in their underwear. Their templates use
/// the Handmaiden's row (454) and wear nothing, and kjk sent them to row
/// 638 as if they had taken their clothes off. With a TSL install (else
/// skipped), each sister keeps row 454 and wears `p_handmaidenbb`, the
/// row's `race` model. The party's Handmaiden (`p_handmaiden`, made in her
/// clothes) wears the same body. Row 454 with nothing put on (as made)
/// wears `p_handmaidenbb`, and with clothes taken off it wears row 638's
/// `p_handmaidenba` (proposed 2026-11-22).
#[test]
fn tsl_sisters_made_dressed() {
    use asset_odyssey::creature::{Dressing, resolve_dressed, resolve_with};
    let discovery = discovery();
    if discovery.get(vfs::Game::Kotor2).is_none() {
        println!("TSL's sisters skipped: no KOTOR 2 install (set KJK_KOTOR2 in .env)");
        return;
    }
    let install = module_source(&discovery, vfs::Game::Kotor2, "261tel").expect("it opens");
    let mut tables = asset_odyssey::tables::Tables::default();
    for template in ["p_handmaiden001", "p_handmaiden002", "p_handmaiden"] {
        let look = resolve_with(&install, template, &mut tables).expect("she resolves");
        assert_eq!(
            (look.appearance, look.body.as_str()),
            (454, "p_handmaidenbb"),
            "{template}"
        );
    }
    for (dressing, appearance, body) in [
        (Dressing::AsMade, 454, "p_handmaidenbb"),
        (Dressing::Changed, 638, "p_handmaidenba"),
    ] {
        let look = resolve_dressed(&install, 454, None, dressing, &mut tables)
            .expect("the appearance resolves");
        assert_eq!(
            (look.appearance, look.body.as_str()),
            (appearance, body),
            "{dressing:?}"
        );
    }
}

/// A template's off hand weapon is drawn only when the equip screen would
/// let it be held there. GitHub issue 569 reported a Mandalorian in the
/// Sandral Grounds on Dantooine (`dan14ad_mand02`) with a blaster rifle in
/// each hand: his template lists one in each, and a blaster rifle can be
/// equipped only in the main hand. With a K1 install (else skipped), he
/// holds the rifle in his main hand and nothing in his off hand (proposed
/// 2026-11-19, issue 569).
#[test]
fn off_hand_rifle_not_held() {
    let discovery = discovery();
    if discovery.get(vfs::Game::Kotor1).is_none() {
        println!("K1's Mandalorian skipped: no KOTOR install (set KJK_KOTOR1 in .env)");
        return;
    }
    let source = module_source(&discovery, vfs::Game::Kotor1, "danm14ad").expect("it opens");
    let look = asset_odyssey::creature::resolve(&source, "dan14ad_mand02").expect("he resolves");
    assert!(look.right_weapon.is_some(), "a rifle in his main hand");
    assert_eq!(look.left_weapon, None, "nothing in his off hand");
}

/// A model's reference node carries the model it names, as the games draw
/// one (`fmt_odyssey::mdl::Model::attach_references`): Lightsaber Hilt
/// Variety's hilts are a blade and a `ref_hilt` node naming the hilt's
/// model, and kjk drew the blade alone. The named model's tree hangs under
/// the node and moves with it. A reference naming `NULL` is left empty, and
/// one naming a model that is not there is reported. No installs (proposed
/// and approved 2026-11-12).
#[test]
fn reference_nodes_carry_their_models() {
    use asset_odyssey::model::ModelIr;
    use fmt_odyssey::mdl::{Face, Mesh, Model, Node, Reference};

    let node = |name: &str, position: [f32; 3], reference: Option<&str>| Node {
        flags: 0,
        number: 0,
        name: name.into(),
        position,
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: reference.map(|model| Reference {
            model: model.into(),
            reattachable: false,
        }),
        emitter: None,
        mesh: None,
        children: Vec::new(),
        animated: false,
    };
    let model = |name: &str, root: Node| Model {
        name: name.into(),
        classification: 0,
        subclassification: 0,
        affected_by_fog: false,
        supermodel: None,
        bounding_box: [0.0; 6],
        radius: 0.0,
        animation_scale: 1.0,
        root,
        animations: Vec::new(),
    };
    // The hilt: one triangle, 0.1 above its root.
    let mut grip = node("grip", [0.0, 0.0, 0.1], None);
    grip.mesh = Some(Mesh {
        bounds: [0.0; 6],
        textures: ["w_lghtsbr_001".into(), "".into(), "".into(), "".into()],
        diffuse: [1.0; 3],
        ambient: [1.0; 3],
        transparency_hint: 0,
        render: true,
        shadow: false,
        lightmapped: false,
        background: false,
        beaming: false,
        rotate_texture: false,
        animate_uv: None,
        positions: vec![[0.0; 3], [0.1, 0.0, 0.0], [0.0, 0.1, 0.0]],
        normals: Vec::new(),
        uv1: Vec::new(),
        uv2: Vec::new(),
        faces: vec![Face {
            normal: [0.0, 0.0, 1.0],
            distance: 0.0,
            material: 0,
            adjacent: [0xffff; 3],
            vertices: [0, 1, 2],
        }],
        indices: Vec::new(),
        skin: None,
        dangly: None,
        aabb: None,
        saber: false,
    });
    let mut hilt_root = node("lghtsbr_blue", [0.0; 3], None);
    hilt_root.children.push(grip);
    let hilt = model("lghtsbr_blue", hilt_root);

    // The saber: `dummy01` 0.2 up, holding the reference to the hilt.
    let mut dummy = node("dummy01", [0.0, 0.0, 0.2], None);
    for (name, named) in [
        ("ref_hilt", "lghtsbr_blue"),
        ("ref_none", "NULL"),
        ("ref_gone", "lghtsbr_gone"),
    ] {
        dummy.children.push(node(name, [0.0; 3], Some(named)));
    }
    let mut root = node("w_lghtsbr_001", [0.0; 3], None);
    root.children.push(dummy);
    let mut saber = model("w_lghtsbr_001", root);

    let mut asked = Vec::new();
    let missing = saber.attach_references(&mut |name| {
        asked.push(name.to_string());
        name.eq_ignore_ascii_case("lghtsbr_blue")
            .then(|| hilt.clone())
    });
    assert_eq!(
        asked,
        ["lghtsbr_blue", "lghtsbr_gone"],
        "NULL is not asked for"
    );
    assert_eq!(missing, ["lghtsbr_gone"]);
    let ir = ModelIr::from_model(&saber);
    let grip = ir
        .node("grip")
        .expect("the hilt hangs under its reference node");
    let parent = grip.parent.map(|parent| ir.nodes[parent].name.as_str());
    assert_eq!(parent, Some("lghtsbr_blue"));
    let height = grip.world[2][3];
    assert!(
        (height - 0.3).abs() < 1e-6,
        "the grip is 0.2 + 0.1 up, not {height}"
    );
    let drawn = ir
        .meshes
        .iter()
        .filter(|mesh| ir.nodes[mesh.node].name == "grip");
    assert_eq!(drawn.count(), 1, "the hilt's mesh is drawn");
}

/// A model node whose flag word is none of the twelve the games know is
/// read as a plain node (QUIRKS Q-0565). GitHub issue 451 reported that
/// the door to M4-78's Central Zone loaded nothing. kjk refused the mod's
/// `l_drdprot` model for a node with the word 0x6310, and with the model
/// the area. A made-up model has four nodes under its root. The first has
/// the word 0x6310, and its lists of children and controllers point
/// outside the file. It keeps its name and its place, and it has no
/// children, no controllers and no mesh. The second is a trigger (0x0401),
/// and its child is read. The third has the mesh bit without the header
/// bit (0x0020) and a name number outside the name table. It is read
/// without a mesh and without a name. The fourth, a plain node, is read
/// after them. No installs (proposed and approved 2026-11-15).
#[test]
fn unknown_model_nodes_read_plain() {
    use fmt_odyssey::mdl::Model;

    const NODE: usize = 80;
    const NAMES: [&str; 5] = ["probe", "odd", "trigger", "below", "last"];
    let outside = [0xffff_fff0u32, 7, 7];
    // (flag word, name number, lists of children, keys and key data).
    // Each node sits `NODE` bytes after the one before it.
    let names_at = 196;
    let nodes_at = names_at + NAMES.len() * 4 + NAMES.iter().map(|n| n.len() + 1).sum::<usize>();
    let at = |i: usize| (nodes_at + i * NODE) as u32;
    let none = [0u32; 3];
    let nodes: [(u16, u16, [u32; 3], [u32; 3]); 6] = [
        (0x0001, 0, [at(6), 4, 4], none),
        (0x6310, 1, outside, outside),
        (0x0401, 2, [at(6) + 16, 1, 1], none),
        (0x0001, 3, none, none),
        (0x0001, 4, none, none),
        (0x0020, 99, none, none),
    ];
    let mut data = vec![0u8; names_at];
    let put = |data: &mut Vec<u8>, at: usize, words: &[u32]| {
        for (i, word) in words.iter().enumerate() {
            data[at + i * 4..at + i * 4 + 4].copy_from_slice(&word.to_le_bytes());
        }
    };
    data[8..13].copy_from_slice(b"probe");
    put(&mut data, 40, &[at(0)]);
    data[136..140].copy_from_slice(b"null");
    put(&mut data, 168, &[at(0)]);
    put(
        &mut data,
        184,
        &[names_at as u32, NAMES.len() as u32, NAMES.len() as u32],
    );
    let mut name_at = names_at + NAMES.len() * 4;
    for name in NAMES {
        data.extend((name_at as u32).to_le_bytes());
        name_at += name.len() + 1;
    }
    for name in NAMES {
        data.extend(name.bytes().chain([0]));
    }
    for (i, (flags, name, children, keys)) in nodes.into_iter().enumerate() {
        let start = data.len();
        data.resize(start + NODE, 0);
        data[start..start + 2].copy_from_slice(&flags.to_le_bytes());
        data[start + 4..start + 6].copy_from_slice(&name.to_le_bytes());
        put(&mut data, start + 16, &[(i as f32).to_bits()]);
        put(&mut data, start + 28, &[1.0f32.to_bits()]);
        put(&mut data, start + 44, &children);
        put(&mut data, start + 56, &keys);
        put(&mut data, start + 68, &keys);
    }
    // The root's children (the odd node, the trigger, the node with the
    // mesh bit, the last node), then the trigger's child.
    for child in [at(1), at(2), at(5), at(4), at(3)] {
        data.extend(child.to_le_bytes());
    }
    let mut mdl = vec![0u8; 12];
    mdl[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
    mdl.extend(data);

    let model = Model::parse(&mdl, &[]).expect("the model reads");
    let read: Vec<_> = (model.root.children.iter())
        .map(|node| {
            (
                node.name.as_str(),
                node.of_known_type(),
                node.children.len(),
                node.controllers.len(),
                node.mesh.is_some(),
                node.position[0],
            )
        })
        .collect();
    assert_eq!(
        read,
        [
            ("odd", false, 0, 0, false, 1.0),
            ("trigger", true, 1, 0, false, 2.0),
            ("", false, 0, 0, false, 5.0),
            ("last", true, 0, 0, false, 4.0),
        ],
        "each node's name, known type, children, controllers, mesh and place"
    );
    assert_eq!(model.root.children[1].children[0].name, "below");
}

/// A creature's body and head take `appearance.2da`'s `envmap` as KOTOR's
/// executable applies it (`asset_odyssey::creature::EnvMap`): a cube map
/// by name, else the area's ARE `DefaultEnvMap` (`DEFAULT`, or an empty
/// cell), none where that is empty; the scene then draws their textures as
/// it draws one whose TXI names that env map, its alpha the env map's mask
/// rather than see-through (a mod's armour showed through itself). With a
/// K1 install (else skipped): a Sith soldier (row 28) and a war droid (66)
/// name `CM_BareMetal`, the red spider droid (437) `Gunmetal`, a player's
/// body (137) the area's, and the Endar Spire's areas have none (proposed
/// 2026-11-10, not yet approved).
#[test]
fn creature_env_maps() {
    use asset_odyssey::creature::EnvMap;
    let named = |name: &str| EnvMap::Named(name.to_string());
    for (cell, area, map) in [
        (Some("cm_baremetal"), None, Some("cm_baremetal")),
        (Some("cm_baremetal"), Some("cm_area"), Some("cm_baremetal")),
        (Some("default"), Some("cm_area"), Some("cm_area")),
        (None, Some("cm_area"), Some("cm_area")),
        (Some("DEFAULT"), None, None),
        (None, Some(""), None),
    ] {
        let envmap = EnvMap::of_cell(cell.map(str::to_string));
        assert_eq!(
            envmap.resolve(area),
            map.map(str::to_string),
            "{cell:?} in {area:?}"
        );
    }
    let discovery = discovery();
    if discovery.get(vfs::Game::Kotor1).is_none() {
        println!("K1's env maps skipped: no KOTOR install (set KJK_KOTOR1 in .env)");
        return;
    }
    let source = module_source(&discovery, vfs::Game::Kotor1, "end_m01aa").expect("it opens");
    let mut tables = asset_odyssey::tables::Tables::default();
    let seen = [28, 66, 437, 137].map(|appearance| {
        asset_odyssey::creature::resolve_appearance(&source, appearance, None, &mut tables)
            .expect("the appearance resolves")
            .envmap
    });
    assert_eq!(
        seen,
        [
            named("cm_baremetal"),
            named("cm_baremetal"),
            named("gunmetal"),
            EnvMap::AreaDefault,
        ]
    );
    let module = asset_odyssey::module::ModuleIr::build("end_m01aa", &source).expect("it builds");
    assert!(
        module
            .areas
            .iter()
            .all(|area| area.default_envmap.is_none())
    );
}

/// The console's table of commands (`commands::probes`): every command
/// is well formed, lines split and their arguments are checked as
/// `docs/CONSOLE.md` says, the `arena` words of earlier scripts give the
/// same orders, the original games' names resolve, completion and "did you
/// mean" find the expected names, and random lines never panic. A mod's
/// `kjkconsole.2da` adds its good rows as commands and skips its broken
/// rows with their reasons, and a damaged table never panics.
#[test]
fn commands() {
    probed("commands", &commands::probes::probes(), 16);
}

/// `docs/CONSOLE.md` is the page `cargo xtask console` writes from the
/// table of commands.
#[test]
fn console_page() {
    let root = approved_tests::workspace();
    let page =
        std::fs::read_to_string(root.join("docs/CONSOLE.md")).unwrap_or_else(|_| String::new());
    assert!(
        page == commands::page::markdown(),
        "docs/CONSOLE.md is stale: run `cargo xtask console`"
    );
}

/// The rulebook (`data/rules/`, proposed 2026-10-24): `docs/RULEBOOK.md`
/// is the page `cargo xtask rulebook` writes from it; every rule is read by
/// the code; every literal constant in `crates/sim` and `crates/sim_core`
/// is a rule's alias or listed in `data/rules/not-rules.txt`
/// (`rules::audit`); a table change
/// changes its cell (`vfs::resolver::change_cell`) and, for each game
/// installed, names a row and a column its table has.
#[test]
fn rulebook() {
    use fmt_odyssey::twoda::TwoDa;
    let change = rules::TableChange {
        game: "k1",
        table: "made",
        row: "Second",
        column: "numdice",
        value: "2",
        why: "a test",
    };
    let mut made = TwoDa {
        columns: vec![b"label".to_vec(), b"numdice".to_vec()],
        row_labels: vec![b"0".to_vec(), b"1".to_vec()],
        cells: vec![
            vec![b"First".to_vec(), b"1".to_vec()],
            vec![b"second".to_vec(), b"1".to_vec()],
        ],
        column_separator: b'\t',
        row_separator: b'\t',
    };
    vfs::resolver::change_cell(&mut made, &change).expect("the row by its label");
    assert_eq!(
        made.int(1, "numdice"),
        Some(2),
        "the labelled row's cell changed"
    );
    assert_eq!(made.int(0, "numdice"), Some(1), "the other row's cell kept");
    let by_number = rules::TableChange { row: "0", ..change };
    vfs::resolver::change_cell(&mut made, &by_number).expect("the row by its number");
    assert_eq!(
        made.int(0, "numdice"),
        Some(2),
        "the numbered row's cell changed"
    );
    let discovery = discovery();
    for game in [vfs::Game::Kotor1, vfs::Game::Kotor2] {
        let Ok(source) = module_source(
            &discovery,
            game,
            if game == vfs::Game::Kotor1 {
                "end_m01aa"
            } else {
                "001ebo"
            },
        ) else {
            continue;
        };
        let problems: Vec<&str> = source
            .0
            .problems
            .iter()
            .filter(|problem| problem.source == vfs::resolver::RULEBOOK)
            .map(|problem| problem.problem.as_str())
            .collect();
        assert!(
            problems.is_empty(),
            "{}'s table changes: {problems:?}",
            game.key()
        );
    }
    let root = approved_tests::workspace();
    let page =
        std::fs::read_to_string(root.join("docs/RULEBOOK.md")).unwrap_or_else(|_| String::new());
    assert!(
        page == rules::page::markdown(),
        "docs/RULEBOOK.md is stale: run `cargo xtask rulebook`"
    );
    let problems = rules::audit::problems(&root);
    assert!(
        problems.is_empty(),
        "the rulebook ({} problems):\n  {}",
        problems.len(),
        problems.join("\n  ")
    );
}

/// Every fixture in `crates/approved_tests/saves` (a code-built save from each
/// pin that moved a stored format, `sim::fixtures`) loads on this build:
/// decoded, re-encoded and decoded the same, and made a world on its level;
/// the kitchen sink leaves no field at its start but those it names; and
/// fixtures from before a `breaking` bump are refused by their version
/// (docs/superpowers/specs/2026-10-28-save-migrations-design.md, 2a).
#[test]
fn old_saves_load() {
    let dir = approved_tests::workspace().join(sim::fixtures::DIR);
    let (level, sink) = sim::fixtures::kitchen_sink();
    let set = |fields: &[&'static str]| {
        fields
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        set(&sim::fixtures::left_at_start(&sink)),
        set(sim::fixtures::LEFT_AT_START),
        "the kitchen sink's fields at their start: give a new field a value in `sim::fixtures`, or name it in LEFT_AT_START with why"
    );
    let mut seen = 0;
    for entry in std::fs::read_dir(&dir).expect("the fixtures folder") {
        let path = entry.expect("a fixture").path();
        if path.extension().is_none_or(|extension| extension != "kjkv") {
            continue;
        }
        let bytes = std::fs::read(&path).expect("a fixture reads");
        let name = path
            .file_name()
            .expect("a fixture's name")
            .to_string_lossy();
        let versions = sim::fixtures::versions_of(&name)
            .unwrap_or_else(|| panic!("{name}: not a fixture's name"));
        // Older than a pending `breaking` bump: its pin retires it.
        if sim::fixtures::refused(versions) {
            let error = sim::Save::decode(&bytes)
                .map(|_| ())
                .expect_err("a fixture before a breaking bump is refused");
            assert!(error.to_string().contains("version"), "{name}: {error}");
            seen += 1;
            continue;
        }
        let save =
            sim::Save::decode(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let again = sim::Save::decode(&save.encode()).expect("a re-encoded save decodes");
        assert_eq!(again, save, "{}: re-encoding changes it", path.display());
        save.world(&level, 2, None)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        seen += 1;
    }
    assert!(seen > 0, "no fixtures in {}", dir.display());
    let newest = dir.join(sim::fixtures::file_name(sim::fixtures::current()));
    assert!(
        newest.exists() || approved_tests::stored_bumps_pending(),
        "no fixture at this build's versions: `cargo run --release -p approved_tests --bin save_fixture`"
    );
    // The kitchen sink as this build writes it, damaged three ways: each
    // refused, none a panic.
    let first = sink.encode();
    let mut newer = first.clone();
    newer[4..8].copy_from_slice(&(sim::fixtures::current().save + 1).to_le_bytes());
    let mut companion = sink.clone();
    let npc = companion
        .script
        .party
        .available
        .values_mut()
        .find(|npc| npc.template_data.is_some())
        .expect("the kitchen sink keeps a companion's template");
    npc.template_data = Some(vec![0xff; 3].into());
    let damaged = [
        ("a newer build's", newer, "version"),
        ("half of one", first[..first.len() / 2].to_vec(), "save"),
        (
            "a broken companion's",
            companion.encode(),
            "a kept companion",
        ),
    ];
    for (what, bytes, says) in damaged {
        let error = sim::Save::decode(&bytes)
            .map(|_| ())
            .expect_err(what)
            .to_string();
        assert!(error.contains(says), "{what}: {error}");
    }
    // A save that v0.25.0-rc.2 wrote after loading one of rc.1: its
    // companion's template still in rc.1's layout. It loads, and the
    // template is written in this build's layout from then on.
    let (resaved, template) = sim::fixtures::resaved_companion(&sink);
    let save = sim::Save::decode(&resaved).expect("a save rc.2 wrote from one of rc.1 loads");
    assert_eq!(
        save.script.party.available[&0].template_data.as_deref(),
        Some(&template[..]),
        "the companion's template is re-encoded in this build's layout"
    );
    // The network's snapshots stay at this build's version alone
    // (`Snapshot::decode`): checked once a stored snapshot is older than
    // this build's, which no fixture is yet.
    for entry in std::fs::read_dir(dir.join("retired")).into_iter().flatten() {
        let path = entry.expect("a retired fixture").path();
        let bytes = std::fs::read(&path).expect("a retired fixture reads");
        let error = sim::Save::decode(&bytes)
            .map(|_| ())
            .expect_err("a retired fixture is refused");
        assert!(
            error.to_string().contains("version"),
            "{}: {error}",
            path.display()
        );
    }
    // A pre-release's save whose snapshot version `main` later gave to
    // another change (#354): read by the pre-release's own layout, named
    // by its file, loads as the fixtures above do.
    let mut prereleases = 0;
    for entry in std::fs::read_dir(dir.join("prerelease")).expect("the pre-release fixtures") {
        let path = entry.expect("a pre-release fixture").path();
        let name = path
            .file_stem()
            .expect("a fixture's name")
            .to_string_lossy();
        let bytes = std::fs::read(&path).expect("a pre-release fixture reads");
        let (save, found) = sim::Save::decode_versioned(&bytes)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        assert_eq!(found.prerelease, Some(&*name), "{}", path.display());
        // Movie Duels' pre-releases saved under its saber rules.
        if name.contains("-md-") {
            assert_eq!(
                save.snapshot.saber_rules,
                sim::combat::saber::SaberRules::DuelAdvanced,
                "{}",
                path.display()
            );
        }
        let again = sim::Save::decode(&save.encode()).expect("a re-encoded save decodes");
        assert_eq!(again, save, "{}: re-encoding changes it", path.display());
        save.world(&level, 2, None)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        prereleases += 1;
    }
    assert!(prereleases > 0, "no pre-release fixtures");
}

/// Every format fixture this build reads, stamped with other data than its
/// levels' (its own level, its place and the module it left), loads
/// re-stamped with the level's digest and walks back into the module it
/// left, re-stamped as it enters; another level, or the module left planned
/// for another player count, is still refused
/// (docs/superpowers/specs/2026-10-28-save-migrations-design.md, 3b).
#[test]
fn stale_stamps_load() {
    let dir = approved_tests::workspace().join(sim::fixtures::DIR);
    let (level, left) = (sim::fixtures::kitchen_sink().0, sim::fixtures::left());
    let stale = |digest: &mut [u8; 32]| digest.iter_mut().for_each(|byte| *byte = !*byte);
    let mut seen = 0;
    for entry in std::fs::read_dir(&dir).expect("the fixtures folder") {
        let path = entry.expect("a fixture").path();
        let name = path.display().to_string();
        let versions = path
            .file_name()
            .and_then(|name| sim::fixtures::versions_of(&name.to_string_lossy()));
        if versions.is_none_or(sim::fixtures::refused) {
            continue;
        }
        let mut save = sim::Save::decode(&std::fs::read(&path).expect("a fixture reads"))
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        stale(&mut save.level.digest);
        if let Some(place) = &mut save.snapshot.place {
            stale(&mut place.digest);
        }
        let mut modules = save.snapshot.stash.to_vec();
        modules
            .iter_mut()
            .for_each(|stashed| stale(&mut stashed.place.digest));
        save.snapshot.stash = sim::Stash::new(modules);

        let restamp = save
            .restamp(&level)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(
            restamp.map(|restamp| (restamp.from, restamp.to)),
            Some((save.level.digest, level.digest())),
            "{name}: its own level re-stamped"
        );
        let load = || {
            save.world(&level, 2, None)
                .unwrap_or_else(|error| panic!("{name}: {error}"))
        };
        let mut world = load();
        let place = world.snapshot().place.expect("the save is in a module");
        assert_eq!(place.digest, level.digest(), "{name}: its place re-stamped");
        assert!(
            world.stale_stamp(&left).is_some(),
            "{name}: the module left is stamped with other data"
        );
        world
            .install(left.clone(), None)
            .unwrap_or_else(|error| panic!("{name}: back into the module left: {error}"));

        let mut recounted = (**left.module().expect("a module")).clone();
        recounted.players += 1;
        let error = load()
            .install(left.clone().with_module(recounted), None)
            .expect_err("the module left, planned for other players");
        assert!(
            matches!(error, sim::InstallError::StashChanged { .. }),
            "{name}: {error}"
        );

        let error = save
            .world(&left, 2, None)
            .map(|_| ())
            .expect_err("a save in another level");
        assert!(error.contains("another level"), "{name}: {error}");
        seen += 1;
    }
    assert!(seen > 0, "no fixture this build reads in {}", dir.display());
}

/// Bump files say how old saves are read (bumps/README.md): a format saves
/// hold, bumped without `[migrations]` or `breaking`, is refused, as is a
/// migration of a format not bumped; and pending bumps of one format get
/// ordered named versions (`sim::since`).
#[test]
fn bump_files() {
    let cases: &[(&str, &str, Result<(), &str>)] = &[
        (
            "ok.toml",
            "[formats]\nsnapshot = \"x\"\n[migrations]\nsnapshot = \"old: none\"\n",
            Ok(()),
        ),
        (
            "breaks.toml",
            "breaking = \"why\"\n[formats]\nsave = \"x\"\n",
            Ok(()),
        ),
        ("net.toml", "[formats]\ninstall = \"x\"\n", Ok(())),
        (
            "bare.toml",
            "[formats]\npack = \"x\"\n",
            Err("pack: say how old saves are read"),
        ),
        (
            "stray.toml",
            "[formats]\nsave = \"x\"\n[migrations]\nsave = \"y\"\nsnapshot = \"z\"\n",
            Err("snapshot is not bumped"),
        ),
        (
            "2026-fix.toml",
            "[formats]\nsave = \"x\"\n[migrations]\nsave = \"y\"\n",
            Err("not a name"),
        ),
        (
            "net-migrated.toml",
            "[formats]\ninstall = \"x\"\n[migrations]\ninstall = \"y\"\n",
            Err("install is not stored in saves"),
        ),
    ];
    for (name, text, expected) in cases {
        let got = bumps::parse_file(name, text).map(|_| ());
        match expected {
            Ok(()) => assert!(got.is_ok(), "{name}: {got:?}"),
            Err(part) => assert!(
                got.as_ref().is_err_and(|error| error.contains(part)),
                "{name}: {got:?}"
            ),
        }
    }
    let migrated = "[formats]\nsave = \"x\"\n[migrations]\nsave = \"y\"\n";
    let mut two = vec![
        bumps::parse_file("b-later.toml", migrated).expect("a migrated bump"),
        bumps::parse_file("a-first.toml", migrated).expect("a migrated bump"),
    ];
    two.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(
        bumps::pending_since(&two, "save"),
        vec![("A_FIRST".to_string(), 1), ("B_LATER".to_string(), 2)]
    );
    // A name a pinned bump took, or two files of one name, is refused by
    // the file: its `since` constant would be another's.
    let pinned = "pub mod save {\n    pub const A_FIRST: crate::Since = crate::Since(crate::Stored::Save, 60);\n}\n";
    let reused = bumps::clashes(&two, pinned).expect_err("a pinned name reused");
    assert!(reused.contains("a-first.toml"), "{reused}");
    two.push(bumps::parse_file("a_first.toml", migrated).expect("a migrated bump"));
    let twice = bumps::clashes(&two, "").expect_err("two files of one name");
    assert!(twice.contains("a_first.toml"), "{twice}");
}

/// Pending bumps are numbered in the order they reached `main`, not by
/// name: a file merged later that sorts first takes the next number, and
/// those `main` already numbered (in saves made by its builds) keep theirs.
/// A branch numbers `main`'s first and its own after, as its merge will.
#[test]
fn bump_files_numbered_as_they_reached_main() {
    let root = std::env::temp_dir().join(format!("kjk-bumps-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(bumps::DIR)).expect("a temp dir");
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .expect("git runs");
        assert!(status.status.success(), "git {args:?}: {status:?}");
    };
    let write = |name: &str| {
        let text = "[formats]\nsave = \"x\"\n[migrations]\nsave = \"y\"\n";
        std::fs::write(root.join(bumps::DIR).join(name), text).expect("a bump file");
    };
    let commit = |name: &str| {
        write(name);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", name]);
    };
    let numbers = || {
        let pending = bumps::pending(&root).expect("the pending bumps");
        bumps::pending_since(&pending, "save")
    };
    let named = |names: &[&str]| -> Vec<(String, u32)> {
        (1..)
            .zip(names)
            .map(|(place, name)| (name.to_string(), place))
            .collect()
    };
    git(&["init", "-q", "-b", "main"]);
    commit("zz-first.toml");
    git(&["checkout", "-q", "-b", "branch"]);
    commit("aa-branch.toml");
    git(&["checkout", "-q", "main"]);
    commit("mm-second.toml");
    let on_main = named(&["ZZ_FIRST", "MM_SECOND"]);
    assert_eq!(numbers(), on_main);

    git(&["checkout", "-q", "branch"]);
    git(&["merge", "-q", "--no-edit", "main"]);
    assert_eq!(numbers(), named(&["ZZ_FIRST", "MM_SECOND", "AA_BRANCH"]));

    // The branch squash-merged: `aa` sorts first but reached `main` last.
    git(&["checkout", "-q", "main"]);
    commit("aa-branch.toml");
    let merged = numbers();
    assert_eq!(merged[..2], on_main[..]);
    assert_eq!(merged, named(&["ZZ_FIRST", "MM_SECOND", "AA_BRANCH"]));

    // A file not yet committed comes last.
    write("ab-new.toml");
    assert_eq!(
        numbers(),
        named(&["ZZ_FIRST", "MM_SECOND", "AA_BRANCH", "AB_NEW"])
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// A folder or a file reached through a symbolic link (a junction on
/// Windows) is indexed under the link's own path, as the games open
/// files through it. A link back up the tree is walked once, not forever,
/// and a link to nothing is skipped. Issue 262: an install whose
/// `streammusic/` was a link played no music.
#[cfg(unix)]
#[test]
fn dir_index_follows_links() {
    use std::os::unix::fs::symlink;
    use vfs::DirIndex;

    let base = std::env::temp_dir().join(format!("kjk-dir-links-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let root = base.join("install");
    let elsewhere = base.join("elsewhere");
    for (path, contents) in [
        (root.join("chitin.key"), "key"),
        (elsewhere.join("music/mus_theme_cult.wav"), "music"),
        (
            elsewhere.join("music/deeper/al_en_undergrnd.wav"),
            "ambience",
        ),
        (elsewhere.join("dialog.tlk"), "talk"),
    ] {
        std::fs::create_dir_all(path.parent().expect("under the base")).expect("a folder");
        std::fs::write(path, contents).expect("a file");
    }
    symlink(elsewhere.join("music"), root.join("StreamMusic")).expect("a folder link");
    symlink(elsewhere.join("dialog.tlk"), root.join("dialog.tlk")).expect("a file link");
    symlink(&root, root.join("loop")).expect("a link up the tree");
    symlink(base.join("nothing"), root.join("broken")).expect("a link to nothing");

    let index = DirIndex::build(&root).expect("the index");
    let keys: Vec<&str> = index.iter().map(|(key, _)| key).collect();
    assert_eq!(
        keys,
        [
            "chitin.key",
            "dialog.tlk",
            "streammusic/deeper/al_en_undergrnd.wav",
            "streammusic/mus_theme_cult.wav",
        ]
    );
    let read = |key: &str| std::fs::read_to_string(index.get(key).expect("indexed")).expect("read");
    assert_eq!(read("streammusic/mus_theme_cult.wav"), "music");
    assert_eq!(read("dialog.tlk"), "talk");
    let _ = std::fs::remove_dir_all(&base);
}

/// The stance sets' sim rules on the made-up skeleton (`kjk sim probes --only "stance sets"`).
#[test]
fn stance_sets_sim() {
    let failed: Vec<String> = sim::trace::stance_probes::probes()
        .into_iter()
        .filter_map(|(name, found)| found.err().map(|why| format!("{name}: {why}")))
        .collect();
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The loader of Movie Duels' stance sets on made-up skeletons
/// (`kjk_game::stance_sets::probes`). Needs `--features rig`; no installs.
#[test]
fn stance_sets_table() {
    #[cfg(not(feature = "rig"))]
    println!("stance_sets_table skipped: run with --features rig (builds the game's library)");
    #[cfg(feature = "rig")]
    probed("stance sets table", &kjk_game::stance_sets::probes(), 12);
}

/// The stance sets' part of the co-op handshake. The host refuses a guest whose
/// Movie Duels stance sets differ only when the host names the entry, and the
/// refusal carries at most 32 sets with names of at most 24 bytes. No installs.
#[test]
fn stance_sets_coop() {
    use net::wire::{
        Credentials, GameFingerprint, MAX_STANCE_NAME, MAX_STANCE_SETS, Reader, Refusal,
        STANCE_GAME,
    };

    // A credentials value that holds the stance entry when `digest` is given.
    let credentials = |digest: Option<[u8; 32]>| Credentials {
        build: "build".to_string(),
        games: digest
            .map(|digest| GameFingerprint {
                game: STANCE_GAME.to_string(),
                digest,
                groups: Vec::new(),
            })
            .into_iter()
            .collect(),
        name: "player".to_string(),
        reconnect: None,
    };
    let refused = Err(Refusal::GameData {
        game: STANCE_GAME.to_string(),
        groups: Vec::new(),
    });
    let checks = [
        ("neither has it", None, None, Ok(())),
        ("only the guest has it", None, Some([1; 32]), Ok(())),
        ("both have the same", Some([1; 32]), Some([1; 32]), Ok(())),
        ("the guest lacks it", Some([1; 32]), None, refused.clone()),
        ("another digest", Some([1; 32]), Some([2; 32]), refused),
    ];
    for (what, host, guest, expected) in checks {
        let got = Credentials::check(&credentials(host), &credentials(guest));
        assert_eq!(got, expected, "{what}");
    }

    // 40 sets with names of 30 bytes, and one name that ends in a character of two bytes.
    let long_sets: Vec<(String, [u8; 32])> = (0..40u8)
        .map(|n| (format!("{n:02}{}", "x".repeat(28)), [n; 32]))
        .collect();
    let multibyte = vec![(format!("{}é", "a".repeat(23)), [7u8; 32])];
    let sets_of = |refusal: &Refusal| match refusal {
        Refusal::Stances { sets, more } => (sets.clone(), *more),
        other => panic!("not a stance refusal: {other:?}"),
    };
    let tables = [
        ("40 sets", &long_sets, MAX_STANCE_SETS, true),
        ("one multibyte name", &multibyte, 1, false),
    ];
    for (what, host, kept, more) in tables {
        let refusal = Refusal::stances(host);
        let (sets, got_more) = sets_of(&refusal);
        assert_eq!(sets.len(), kept, "{what}: the sets kept");
        assert_eq!(got_more, more, "{what}: the more flag");
        for ((name, digest), (host_name, host_digest)) in sets.iter().zip(host.iter()) {
            assert!(name.len() <= MAX_STANCE_NAME, "{what}: {name} is too long");
            assert!(
                host_name.starts_with(name.as_str()),
                "{what}: {name} is a cut"
            );
            assert_eq!(digest[..], host_digest[..4], "{what}: the digest's start");
        }
        let mut bytes = Vec::new();
        refusal.encode(&mut bytes);
        // The 40-set row is the largest refusal, at 931 bytes.
        assert!(bytes.len() <= 1000, "{what}: {} bytes", bytes.len());
        let mut reader = Reader::new(&bytes);
        assert_eq!(
            Refusal::decode(&mut reader),
            Ok(refusal),
            "{what}: round trip"
        );
        assert_eq!(reader.finish(), Ok(()), "{what}: nothing left over");
    }
    assert_eq!(
        sets_of(&Refusal::stances(&multibyte)).0[0].0,
        "a".repeat(23),
        "a cut never splits a character"
    );

    // What a client tells its player. The host's names arrive cut to 24 bytes.
    let long = "_humanoid_kotor+BastilaShan";
    let cut = &long[..MAX_STANCE_NAME];
    let host_sets = |names: &[(&str, u8)]| -> Vec<(String, [u8; 4])> {
        names
            .iter()
            .map(|(name, digest)| (name.to_string(), [*digest; 4]))
            .collect()
    };
    let here_sets = |names: &[(&str, u8)]| -> Vec<(String, [u8; 32])> {
        names
            .iter()
            .map(|(name, digest)| (name.to_string(), [*digest; 32]))
            .collect()
    };
    let differs = "The host's Movie Duels stance sets differ from this machine's";
    let texts = [
        (
            "no sets here",
            host_sets(&[("alpha", 1)]),
            false,
            here_sets(&[]),
            "The host plays Movie Duels Advanced with Movie Duels' stances. This machine has no Movie Duels, so it cannot join.".to_string(),
        ),
        (
            "one set differs",
            host_sets(&[("alpha", 1), ("beta", 2)]),
            false,
            here_sets(&[("alpha", 9), ("beta", 2)]),
            format!("{differs}: alpha."),
        ),
        (
            "more than fit",
            host_sets(&[("alpha", 1), ("beta", 2)]),
            true,
            here_sets(&[("alpha", 9), ("beta", 2)]),
            format!("{differs}: alpha. There are more."),
        ),
        (
            "a long name with the same digest",
            host_sets(&[(cut, 3)]),
            false,
            here_sets(&[(long, 3), ("beta", 2)]),
            format!("{differs}."),
        ),
        (
            "a long name with another digest",
            host_sets(&[(cut, 3)]),
            false,
            here_sets(&[(long, 4)]),
            format!("{differs}: {cut}."),
        ),
        (
            "nothing named differs",
            host_sets(&[("alpha", 1)]),
            false,
            here_sets(&[("alpha", 1)]),
            format!("{differs}."),
        ),
        (
            "nothing named differs, and more",
            host_sets(&[("alpha", 1)]),
            true,
            here_sets(&[("alpha", 1)]),
            format!("{differs}. There are more."),
        ),
    ];
    for (what, host, more, here, expected) in texts {
        assert_eq!(
            Refusal::stances_text(&host, more, &here),
            expected,
            "{what}"
        );
    }
}

/// The finder of `kjk original`'s library (`original_find`) on the installed
/// games' own programs. For each installed KOTOR 1 and KOTOR 2, the program
/// is read from its file and the finder must find every function and field.
/// No address of a game is compared, since none may be written in kjk. The
/// two functions it finds must lie in the program's code, the app manager's
/// global must lie outside it, and the client app's internal half must lie
/// one pointer after the client app's start. A game that is not installed is
/// skipped, and so is a Windows program that Steam's DRM still holds
/// encrypted. (proposed 2026-11-16)
#[test]
fn original_warp_list_found() {
    let discovery = discovery();
    let mut checked = 0;
    for (game, mac_program, windows_program) in [
        (vfs::Game::Kotor1, "KOTOR_Exe", "swkotor.exe"),
        (vfs::Game::Kotor2, "KOTOR2sub", "swkotor2.exe"),
    ] {
        let Some(install) = discovery.get(game) else {
            println!(
                "{}: skipped, not found (set {} in .env)",
                game.key(),
                game.env_var()
            );
            continue;
        };
        let Some(path) = program_file(&install.root, mac_program, windows_program) else {
            println!(
                "{}: skipped, no {mac_program} or {windows_program}",
                game.key()
            );
            continue;
        };
        let bytes = std::fs::read(&path).expect("the program reads");
        let (image, wrapped) =
            program_image(&bytes).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
        let found = match original_find::find(&image) {
            Ok(found) => found,
            Err(_) if wrapped => {
                println!(
                    "{}: skipped, its code is encrypted by Steam's DRM",
                    game.key()
                );
                continue;
            }
            Err(missing) => panic!("{}: {missing}", path.display()),
        };
        let code = image.code_at..image.code_at + image.code.len() as u64;
        assert!(code.contains(&found.on_module_picked), "{}", game.key());
        assert!(code.contains(&found.populate_modules), "{}", game.key());
        assert_ne!(found.on_module_picked, found.populate_modules);
        assert!(!code.contains(&found.app_manager), "{}", game.key());
        assert!(found.menu_path[0] > 0, "{}", game.key());
        assert_eq!(found.menu_path[1], image.bitness.pointer_size());
        for (name, offset) in [
            ("menu", found.menu_path[2]),
            ("drawn", found.drawn),
            ("picked", found.picked),
            ("modules", found.modules),
            ("control_check", found.control_check),
        ] {
            assert!(offset > 0, "{}: {name} is at offset 0", game.key());
        }
        assert_ne!(found.picked, found.modules);
        println!("{}: {} found", game.key(), path.display());
        checked += 1;
    }
    println!("{checked} programs checked");
}

/// The program of an install: the Mac port's, inside its app, or the
/// Windows build's, in the install's folder.
fn program_file(
    root: &std::path::Path,
    mac_program: &str,
    windows_program: &str,
) -> Option<std::path::PathBuf> {
    let windows = root.join(windows_program);
    if windows.is_file() {
        return Some(windows);
    }
    std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "app"))
        .map(|app| app.join("Contents/MacOS").join(mac_program))
        .find(|program| program.is_file())
}

/// A program file as the finder reads it, and whether it is wrapped in
/// Steam's DRM. A Mac program is a 64-bit Mach-O file, or a universal file
/// that holds one. A Windows program is a 32-bit PE file.
fn program_image(bytes: &[u8]) -> Result<(original_find::Image<'_>, bool), String> {
    use original_find::{Bitness, Image};
    let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    match bytes.get(..4) {
        Some([0xca, 0xfe, 0xba, 0xbe]) => {
            // A universal file's header is big-endian. Each of its programs
            // has 20 bytes: its CPU type, CPU subtype, offset, size and
            // alignment.
            let be = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
            const X86_64: u32 = 0x0100_0007;
            let offset = (0..be(4) as usize)
                .map(|index| 8 + 20 * index)
                .find(|entry| be(*entry) == X86_64)
                .map(|entry| be(entry + 8) as usize)
                .ok_or("the universal file holds no x86_64 program")?;
            program_image(&bytes[offset..])
        }
        Some([0xcf, 0xfa, 0xed, 0xfe]) => {
            let section = |segment: &[u8], name: &[u8]| {
                let mut at = 32;
                for _ in 0..u32_at(16) {
                    const SEGMENT_64: u32 = 0x19;
                    if u32_at(at) == SEGMENT_64 {
                        for index in 0..u32_at(at + 64) as usize {
                            let header = at + 72 + 80 * index;
                            let text = |from: usize| {
                                let field = &bytes[header + from..header + from + 16];
                                &field[..field.iter().position(|b| *b == 0).unwrap_or(16)]
                            };
                            if text(0) == name && text(16) == segment {
                                let address = u64::from_le_bytes(
                                    bytes[header + 32..header + 40].try_into().expect("8 bytes"),
                                );
                                let size = u64::from_le_bytes(
                                    bytes[header + 40..header + 48].try_into().expect("8 bytes"),
                                ) as usize;
                                let offset = u32_at(header + 48) as usize;
                                return Some((&bytes[offset..offset + size], address));
                            }
                        }
                    }
                    at += u32_at(at + 4) as usize;
                }
                None
            };
            let (code, code_at) = section(b"__TEXT", b"__text").ok_or("no __text section")?;
            let strings = section(b"__TEXT", b"__cstring").ok_or("no __cstring section")?;
            let image = Image {
                code,
                code_at,
                data: vec![strings],
                bitness: Bitness::Bits64,
            };
            Ok((image, false))
        }
        Some([b'M', b'Z', ..]) => {
            let header = u32_at(0x3c) as usize;
            let optional = u16_at(header + 20) as usize;
            let base = u64::from(u32_at(header + 24 + 28));
            let mut code = None;
            let mut data = Vec::new();
            let mut wrapped = false;
            for index in 0..u16_at(header + 6) as usize {
                let entry = header + 24 + optional + 40 * index;
                let name = &bytes[entry..entry + 8];
                let size = (u32_at(entry + 8) as usize).min(u32_at(entry + 16) as usize);
                let address = base + u64::from(u32_at(entry + 12));
                let raw = u32_at(entry + 20) as usize;
                let section = (&bytes[raw..raw + size], address);
                match name {
                    // Steam's DRM adds this section. It decrypts the code
                    // only once the game runs.
                    b".bind\0\0\0" => wrapped = true,
                    b".text\0\0\0" => code = Some(section),
                    b".rdata\0\0" | b".data\0\0\0" => data.push(section),
                    _ => {}
                }
            }
            let (code, code_at) = code.ok_or("no .text section")?;
            let image = Image {
                code,
                code_at,
                data,
                bitness: Bitness::Bits32,
            };
            Ok((image, wrapped))
        }
        _ => Err("not a Mach-O or PE program".into()),
    }
}

const PREPASS_READERS: [(&str, &str); 12] = [
    (
        "saber_capsule.rs",
        "While a lightsaber blade is lit and the depth prepass is left out, `saber_capsule::fill_depth` copies the main pass's depth into the prepass's depth texture for the blade's shader. It reads no prepass and declares nothing.",
    ),
    (
        "saber_capsule.wesl",
        "A lightsaber blade reads the depth so that its glow and core stop at what is nearer, such as the emitter's metal and the hand. It declares nothing. While a blade is lit and the prepass is left out, `saber_capsule::fill_depth` copies the main pass's depth into the prepass texture before the see-through surfaces are drawn.",
    ),
    (
        "dlss_pass.rs",
        "kjk's DLSS pass reads the depth and the motion. `temporal::apply` declares `Need::TEMPORAL` for it.",
    ),
    (
        "fsr_pass/render.rs",
        "The FSR pass reads the depth and the motion. `temporal::apply` declares `Need::TEMPORAL` for it.",
    ),
    (
        "upscale.rs",
        "kjk's upscaler reads the depth and the motion. `temporal::apply` declares `Need::TEMPORAL` for it.",
    ),
    (
        "reshade.rs",
        "ReShade depth rescaling reads the sub-viewport prepass depth only while upscaling is active (`drawn != full`), for which `temporal::apply` declares `Need::TEMPORAL`.",
    ),
    (
        "odyssey.wesl",
        "Ambient occlusion reads the depth, and its debug view of the normals reads the normals (`ambient_occlusion::mark` declares `Need::AMBIENT_OCCLUSION` for both); `rolloff::mark` also declares the depth prepass for contact shadows, modern water, and soft particles.",
    ),
    (
        "motion_debug.wesl",
        "The motion debug view reads the motion. `temporal::motion_debug` declares `Need::TEMPORAL` for it.",
    ),
    (
        "rt_direct.rs",
        "ReSTIR DI reads full depth, normals, and motion. `rolloff::mark` declares `phase6 rt` (`PrepassNeeds`) for it.",
    ),
    (
        "ssr.rs",
        "SSR reads full depth and normals. `ssr::mark` declares `ssr` (`PrepassNeeds`) for it.",
    ),
    (
        "volumetrics.rs",
        "Volumetrics reads full depth. `volumetrics::mark` declares `volumetrics` (`PrepassNeeds`) for it.",
    ),
    (
        "frame_gen/render.rs",
        "FSR 3.1 frame generation reads the depth and the motion. `frame_gen::render::declare_prepass_needs` declares `Need::TEMPORAL` for it.",
    ),
];

const PREPASS_READS: [&str; 6] = [
    "depth_prepass_texture",
    "normal_prepass_texture",
    "motion_vector_prepass_texture",
    "prepass_utils::",
    "prepass::utils::",
    "ViewPrepassTextures",
];

/// Proposed 2026-11-18, awaiting approval.
#[test]
fn prepass_readers_declared() {
    fn walk(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("the game's sources") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                walk(&path, files);
            } else if path
                .extension()
                .is_some_and(|ext| ext == "rs" || ext == "wesl")
            {
                files.push(path);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../game/src");
    let mut files = Vec::new();
    walk(&root, &mut files);
    let mut readers: Vec<String> = files
        .iter()
        .filter(|path| {
            let text = std::fs::read_to_string(path).expect("a source file");
            text.lines()
                .map(|line| line.split("//").next().unwrap_or(""))
                .any(|code| PREPASS_READS.iter().any(|read| code.contains(read)))
        })
        .map(|path| {
            let relative = path.strip_prefix(&root).expect("under the sources");
            relative.to_string_lossy().replace('\\', "/")
        })
        .collect();
    readers.sort();
    let mut listed: Vec<String> = PREPASS_READERS
        .iter()
        .map(|(file, _)| file.to_string())
        .collect();
    listed.sort();
    assert!(files.len() > 100, "the game's sources found at {root:?}");
    assert_eq!(
        readers, listed,
        "the files reading a prepass's texture, against PREPASS_READERS"
    );
    println!("{} prepass readers, each declared", readers.len());
}

/// An area's weather and Jedi Academy's ambient effects in the level
/// editor (`level_edit::settings`, `level_edit::effects`, proposed
/// 2026-11-24, awaiting approval), on an ARE and a `kjk-area.toml` the
/// test makes. A chance of weather is from 0 to 100 and the wind from 0 to
/// 2; a room is marked dry by its name, in any case, and an unknown room
/// is refused. An effect's path is kept as `effects/<folder>/<name>.efx`
/// however it is given, and played by `<folder>/<name>`; it points
/// straight up at a pitch of 90, its `[[effect]]` table reads back the
/// same, and a pitch past 90 or a pace under 0.05 seconds is refused. A
/// new map's rooms list keeps a room's dryness when it is made again. No
/// installs.
#[test]
fn level_edit_weather_and_effects() {
    use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue};
    use level_edit::effects::{AmbientEffect, effect_path, played_name, problem};
    use level_edit::settings::{check_weather, dry_rooms, set_dry_room};

    assert!(check_weather("ChanceSnow", 100).is_ok());
    assert!(check_weather("ChanceSnow", 101).is_err());
    assert!(check_weather("WindPower", 2).is_ok());
    assert!(check_weather("WindPower", 3).is_err());

    let field = |label: &str, value: GffValue| GffField {
        label: label.as_bytes().to_vec(),
        value,
    };
    let mut are = Gff {
        file_type: *b"ARE ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![field(
                "Rooms",
                GffValue::List(
                    ["kjk_hoth_01", "kjk_hoth_02"]
                        .into_iter()
                        .map(|name| GffStruct {
                            id: 0,
                            fields: vec![field(
                                "RoomName",
                                GffValue::String(name.as_bytes().to_vec()),
                            )],
                        })
                        .collect(),
                ),
            )],
        },
    };
    set_dry_room(&mut are, "KJK_HOTH_02", true).unwrap();
    assert!(set_dry_room(&mut are, "kjk_hoth_09", true).is_err());
    assert_eq!(
        dry_rooms(&are),
        vec![
            ("kjk_hoth_01".to_string(), false),
            ("kjk_hoth_02".to_string(), true)
        ]
    );

    assert_eq!(effect_path(r"env\Fire"), "effects/env/fire.efx");
    assert_eq!(effect_path("effects/env/fire.efx"), "effects/env/fire.efx");
    assert_eq!(played_name("effects/env/fire.efx"), "env/fire");
    let effect = AmbientEffect::new("effect-1", "env/fire", [1.5, -2.0, 0.25]);
    let up = effect.forward();
    assert!(up[0].abs() < 1e-6 && up[1].abs() < 1e-6 && (up[2] - 1.0).abs() < 1e-6);
    let mut area = level_edit::KjkArea::default();
    area.effects.push(effect.clone());
    assert_eq!(level_edit::KjkArea::parse(&area.write()).unwrap(), area);
    assert!(
        problem(&AmbientEffect {
            pitch: 95.0,
            ..effect.clone()
        })
        .is_err()
    );
    assert!(
        problem(&AmbientEffect {
            every: 0.01,
            ..effect.clone()
        })
        .is_err()
    );
    println!("weather set and rooms kept dry; an effect written and read back the same");
}

/// Kinds of light fitting and the bake's room levels changed in the level
/// editor (`level_edit::kinds`, `level_edit::levels`, proposed 2026-11-20,
/// awaiting approval), on rule files the test makes. A kind's `[[kind]]`
/// entry changes in place, its fields keeping their places, and every
/// other line stays; a kind made no lamp keeps only its name. Its
/// `[[fitting]]` changes in place with its other fields kept, or is added
/// at the end. A levels file keeps every line but the changed room's, loses
/// a room that has no level any more, and gains a new room at its end. A
/// module whose bake aimed at a share of each room's level aims at its
/// levels file instead, and a module with no entry gets one. In the editor
/// a kind's change and a room's level are undone. No installs.
#[test]
fn level_edit_light_rules() {
    use level_edit::kinds::{KindEdit, read_kind, write_fitting, write_kind};
    use level_edit::levels::{bake_entry, read_levels, with_levels_file, write_levels};
    use level_edit::{Edit, Editor, Project, git};

    let kinds = "# The kinds.\n\
                 \n\
                 [[kind]]\n\
                 texture = \"lda_lite01\"\n\
                 on = \"room\"\n\
                 form = \"panel\"\n\
                 colour = [1.0, 0.93, 0.76]\n\
                 reach = 2.5\n\
                 strength = 1.1\n\
                 cone = 0.2\n\
                 \n\
                 [[kind]]\n\
                 texture = \"plc_bed1\"\n\
                 on = \"placeable\"\n\
                 lamp = false\n";
    let mut kind = read_kind(kinds, "lda_lite01", false).unwrap();
    assert_eq!(kind.strength, 1.1);
    assert!(
        read_kind(kinds, "lda_lite01", true).is_none(),
        "not on placeables"
    );
    kind.colour = [0.3, 0.5, 1.0];
    kind.strength = 2.5;
    let written = write_kind(kinds, &kind).unwrap();
    let changed: Vec<&str> = written
        .lines()
        .zip(kinds.lines())
        .filter(|(new, old)| new != old)
        .map(|(new, _)| new)
        .collect();
    assert_eq!(changed, ["colour = [0.3, 0.5, 1.0]", "strength = 2.5"]);
    assert_eq!(read_kind(&written, "lda_lite01", false).unwrap(), kind);
    let off = KindEdit {
        lamp: false,
        ..kind.clone()
    };
    assert!(
        !read_kind(&write_kind(kinds, &off).unwrap(), "lda_lite01", false)
            .unwrap()
            .lamp
    );

    let fittings = "[rules]\n\
                    strong = 1.1\n\
                    \n\
                    [[fitting]]\n\
                    game = \"k1\"\n\
                    texture = \"lda_lite01\"\n\
                    on = \"room\"\n\
                    form = \"panel\"\n\
                    colour = [1.0, 0.93, 0.76]\n\
                    reach = 2.5\n\
                    strength = 1.1\n\
                    cone = 0.2\n\
                    says = \"A warm pool.\"\n\
                    reason = \"Warmer than stored.\"\n";
    let told = KindEdit {
        reason: "Blue for the test.".into(),
        ..kind.clone()
    };
    let fitted = write_fitting(fittings, "k1", &told).unwrap();
    let keys: Vec<&str> = fitted
        .lines()
        .skip(4)
        .filter_map(|line| line.split(" = ").next())
        .collect();
    assert_eq!(
        keys,
        [
            "game", "texture", "on", "form", "colour", "reach", "strength", "cone", "says",
            "reason"
        ]
    );
    assert!(fitted.contains("reason = \"Blue for the test.\""));
    assert!(fitted.starts_with("[rules]\nstrong = 1.1\n\n[[fitting]]"));
    let other = KindEdit {
        texture: "lda_lite02".into(),
        ..kind.clone()
    };
    let added = write_fitting(fittings, "k1", &other).unwrap();
    assert!(
        added.starts_with(fittings),
        "a new kind's fitting goes at the end"
    );
    assert!(added.ends_with("cone = 0.2\n"));

    let levels = "# Approved.\n\
                  m13aa_01a 0.7184\n\
                  m13aa_02a 0.4756\n\
                  m13aa_02b 0.169\n";
    let mut wanted = read_levels(levels);
    assert_eq!(wanted.len(), 3);
    wanted.insert("m13aa_01a".into(), 0.65);
    wanted.remove("m13aa_02a");
    wanted.insert("m13aa_09z".into(), 0.3);
    assert_eq!(
        write_levels(Some(levels), &wanted, "unused"),
        "# Approved.\nm13aa_01a 0.6500\nm13aa_02b 0.169\nm13aa_09z 0.3000\n"
    );

    let bake = "[default]\n\
                share = 1.0\n\
                of = \"lit\"\n\
                \n\
                [modules.101per]\n\
                share = 0.6\n\
                ceiling = 0.22\n\
                of = \"live\"\n";
    assert_eq!(bake_entry(bake, "101per").share, Some(0.6));
    assert!(!bake_entry(bake, "danm13").own);
    let held = with_levels_file(bake, "101per", "levels/101per.txt").unwrap();
    let entry = bake_entry(&held, "101per");
    assert_eq!(
        (
            entry.share,
            entry.ceiling,
            entry.levels.as_deref(),
            entry.of.as_str()
        ),
        (None, None, Some("levels/101per.txt"), "live")
    );
    let new = with_levels_file(bake, "danm13", "levels/danm13.txt").unwrap();
    assert!(new.starts_with(bake));
    assert_eq!(
        bake_entry(&new, "danm13").levels.as_deref(),
        Some("levels/danm13.txt")
    );

    // A first bake's log gives each room the share of its level, at most
    // the ceiling; a sun's numbers are passed as `bake.sh` passes them.
    let log = "  each room's original level, ...
                   m12aa_01b: original 0.2000, colour 0.2 0.2 0.2, lit 0.5000
                   m12aa_01c: original 0.1000, colour 0.1 0.1 0.1, lit 0.2000
                   m12aa_01b: 1200, live 0.3000; a 0.2 0.2 x1.0; b 0.2 0.2 0.2 x1.0
";
    let lit = level_edit::levels::levels_from_log(log, "lit", 0.6, Some(0.22));
    assert_eq!(lit.get("m12aa_01b"), Some(&0.22));
    assert!((lit["m12aa_01c"] - 0.12).abs() < 1e-6);
    let original = level_edit::levels::levels_from_log(log, "original", 1.0, None);
    assert_eq!(original.get("m12aa_01c"), Some(&0.1));
    let live = level_edit::levels::levels_from_log(log, "live", 1.0, None);
    assert_eq!(live.len(), 1);
    assert_eq!(live.get("m12aa_01b"), Some(&0.3));
    let sunny = "[modules.danm13]
                 levels = \"levels/danm13.txt\"
                 even = false
                 sun = { toward = [0.383, 0.663, 0.643], colour = [1.07, 0.96, 0.6], sky = [0.42, 0.44, 0.3], width = 0.01, skylights = [\"sky01\", \"sky02\"] }
";
    let entry = bake_entry(sunny, "danm13");
    assert!(!entry.even);
    assert_eq!(
        entry.sun_args.as_deref(),
        Some("0.383 0.663 0.643 1.07 0.96 0.6 0.42 0.44 0.3 0.01")
    );
    assert_eq!(entry.skylights.as_deref(), Some("sky01 sky02"));
    // A project's sun 500 m over the level's middle, reaching 2000 m: a
    // surface facing it takes 2000² / 2500² = 0.64 of its colour, and the
    // whole sky half of that. A sun out of reach gives the bake none.
    let sun = level_edit::area::SunLight {
        at: [0.0, 0.0, 500.0],
        colour: [0.4, 0.4, 0.4],
        multiplier: 1.0,
        radius: 2000.0,
    };
    assert_eq!(
        level_edit::levels::project_sun_args(&sun, [0.0; 3]).as_deref(),
        Some("0.0000 0.0000 1.0000 0.2560 0.2560 0.2560 0.1280 0.1280 0.1280 0.0100")
    );
    assert!(level_edit::levels::project_sun_args(&sun, [0.0, 0.0, -1600.0]).is_none());

    let mut editor = Editor::new(Project::new(
        &std::env::temp_dir().join("kjk-light-rules"),
        "k1",
        "danm13",
        "m13aa",
        git::empty(),
    ));
    editor.apply(Edit::SetKind(kind.clone())).unwrap();
    editor
        .apply(Edit::SetLevel("M13AA_01A".into(), Some(0.5)))
        .unwrap();
    assert_eq!(editor.project.levels.get("m13aa_01a"), Some(&0.5));
    assert!(
        editor
            .apply(Edit::SetLevel("m13aa_01a".into(), Some(9.0)))
            .is_err()
    );
    assert!(editor.undo() && editor.undo());
    assert!(editor.project.kinds.is_empty() && editor.project.levels.is_empty());
    println!("a kind and a room's level written, every other line kept");
}

/// The key of a scene's grid of fitted lights in the store
/// (`kjk_game::fitted_lights::grid_key`, proposed 2026-12-10, awaiting
/// approval), on an empty scene and a lamp model the test makes. Equal
/// inputs give equal keys. Each of these gives another key: another
/// project's or mod's kinds of fitting, another digest of the level's
/// content, another `fittings.toml`, a lamp added, that lamp turned off,
/// and that lamp tilted. No installs.
#[cfg(feature = "rig")]
#[test]
fn fitted_grid_key_follows_light_inputs() {
    use kjk_game::fitted_lights::{LightInputs, grid_key};
    use kjk_game::viewer::{LoadedScene, Placed};

    let inputs = LightInputs {
        data: [
            "kinds of k1".into(),
            "kinds of tsl".into(),
            "fittings".into(),
        ],
        own_kinds: [Some("[[kind]]".to_string()), None],
        level: Some([1; 32]),
    };
    let empty = LoadedScene::default();
    let key = |loaded: &LoadedScene, inputs: &LightInputs| grid_key(loaded, "k1", inputs);
    let first = key(&empty, &inputs);
    assert_eq!(first, key(&empty, &inputs.clone()));

    let changed: [(&str, LightInputs); 4] = [
        (
            "KOTOR's own kinds",
            LightInputs {
                own_kinds: [Some("[[kind]]\nform = \"faint\"".to_string()), None],
                ..inputs.clone()
            },
        ),
        (
            "The Sith Lords' own kinds",
            LightInputs {
                own_kinds: [Some("[[kind]]".to_string()), Some(String::new())],
                ..inputs.clone()
            },
        ),
        (
            "the level's digest",
            LightInputs {
                level: Some([2; 32]),
                ..inputs.clone()
            },
        ),
        (
            "fittings.toml",
            LightInputs {
                data: [
                    "kinds of k1".into(),
                    "kinds of tsl".into(),
                    "fittings, changed".into(),
                ],
                ..inputs.clone()
            },
        ),
    ];
    for (what, other) in changed {
        assert_ne!(first, key(&empty, &other), "{what}");
    }

    // A lamp placed by hand, on its own model.
    let lamp = asset_odyssey::model::ModelIr {
        name: "plc_lamp".into(),
        supermodel: None,
        nodes: Vec::new(),
        meshes: Vec::new(),
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
    };
    let lit = |on: bool, attach: Option<asset_odyssey::model::Matrix>| {
        let mut loaded = LoadedScene::default();
        loaded.models.push(Placed {
            ir: lamp.clone(),
            offset: [1.0, 2.0, 0.0],
            facing: 0.0,
            is_static: false,
            attach,
            hook: None,
            hook_local: None,
            clip: None,
            envmap: None,
            room_glow: false,
        });
        loaded.lamps.push((Some(0), on));
        key(&loaded, &inputs)
    };
    let tilted = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let keys = [
        first,
        lit(true, None),
        lit(false, None),
        lit(true, Some(tilted)),
    ];
    for (n, one) in keys.iter().enumerate() {
        for other in &keys[n + 1..] {
            assert_ne!(one, other);
        }
    }
    assert_eq!(keys[1], lit(true, None));
}

/// Lights placed by hand in the level editor (`level_edit::lights`,
/// proposed 2026-11-20, awaiting approval), on a `fittings.toml` the test
/// makes: comments, a `[[fitting]]` and the `[[placed]]` lights of two
/// areas. One area's lights read back with their reason, and replacing
/// them leaves every other line of the file as it was, the other area's
/// lights and the comments included; the new lights read back as written,
/// and writing them again changes nothing. A light the file does not have
/// yet goes at the end. In the editor a light is added, moved, turned (its
/// aim turns about Z, its height kept), copied and deleted, and undone. A
/// new map keeps its lights in `kjk-area.toml`; an installed level's are
/// left out of it. No installs.
#[test]
fn level_edit_fitted_lights() {
    use level_edit::lights::{read_placed, write_placed};
    use level_edit::{Edit, Editor, KjkArea, PlacedLight, Project, Target, git};

    let file = "# The rules.\n\
                [rules]\n\
                strong = 1.1\n\
                \n\
                # A kind that differs.\n\
                [[fitting]]\n\
                game = \"k1\"\n\
                texture = \"lza_lit01\"\n\
                strength = 1.7\n\
                \n\
                [[placed]]\n\
                game = \"tsl\"\n\
                area = \"602dan\"\n\
                at = [-27.5, -3.2, 12.8]\n\
                colour = [1.0, 0.96, 0.88]\n\
                radius = 7.0\n\
                reason = \"Daylight from the windows.\"\n\
                \n\
                [[placed]]\n\
                game = \"k1\"\n\
                area = \"danm13\"\n\
                at = [1.0, 2.0, 3.0]\n\
                colour = [0.8, 0.24, 0.2]\n\
                radius = 5.0\n\
                aim = [0.0, 0.0, -1.0]\n\
                cone = 0.7\n\
                reason = \"A lamp the art shows.\"\n\
                \n\
                [[placed]]\n\
                game = \"tsl\"\n\
                area = \"221tel\"\n\
                at = [-33.657, -9.177, 4.675]\n\
                colour = [0.8, 0.24, 0.2]\n\
                radius = 5.0\n";
    let enclave = read_placed(file, "k1", "danm13").unwrap();
    assert_eq!(enclave.len(), 1);
    assert_eq!(enclave[0].reason, "A lamp the art shows.");
    assert_eq!(enclave[0].cone, 0.7);
    let lights = vec![
        PlacedLight {
            at: [4.0, 5.0, 2.5],
            colour: [1.0, 0.9, 0.7],
            radius: 6.0,
            reason: "Light for the council.".into(),
            ..PlacedLight::default()
        },
        PlacedLight {
            at: [8.0, 5.0, 3.0],
            radius: 4.0,
            aim: [0.0, 0.0, -1.0],
            cone: 0.7,
            way: [1.0, 0.0, 0.0],
            half: 1.5,
            ..PlacedLight::default()
        },
    ];
    let written = write_placed(file, "k1", "danm13", &lights).unwrap();
    assert_eq!(read_placed(&written, "k1", "danm13").unwrap(), lights);
    let others = |text: &str| -> String {
        // The text without danm13's tables.
        let mut kept = String::new();
        for block in text.split("\n[[placed]]\n") {
            if !block.contains("area = \"danm13\"") {
                kept.push_str(block);
                kept.push('|');
            }
        }
        kept
    };
    assert_eq!(
        others(&written),
        others(file),
        "the rest of the file is kept"
    );
    assert_eq!(
        write_placed(&written, "k1", "danm13", &lights).unwrap(),
        written
    );
    let new = write_placed(file, "k1", "end_m01aa", &lights[..1]).unwrap();
    assert!(new.starts_with(file), "a new area's lights go at the end");
    assert_eq!(read_placed(&new, "k1", "end_m01aa").unwrap(), lights[..1]);

    let mut editor = Editor::new(Project::new(
        &std::env::temp_dir().join("kjk-fitted-lights"),
        "k1",
        "danm13",
        "m13aa",
        git::empty(),
    ));
    editor.apply(Edit::AddLight(lights[0].clone())).unwrap();
    editor
        .apply(Edit::Move(Target::Light(0), [1.0, 1.0, 2.0]))
        .unwrap();
    editor.apply(Edit::Turn(Target::Light(0), 90.0)).unwrap();
    let turned = &editor.project.kjk.lights[0];
    assert!(turned.aim[0].abs() < 1e-6 && (turned.aim[1] - 1.0).abs() < 1e-6);
    editor.apply(Edit::Duplicate(Target::Light(0))).unwrap();
    assert_eq!(editor.project.kjk.lights.len(), 2);
    editor.apply(Edit::Delete(Target::Light(1))).unwrap();
    assert!(
        editor
            .apply(Edit::AddLight(PlacedLight {
                radius: 0.0,
                ..PlacedLight::default()
            }))
            .is_err()
    );
    assert!(
        editor
            .apply(Edit::Move(Target::Fitted(0), [0.0; 3]))
            .is_err()
    );
    // The delete, the copy, the turn and the move undone.
    assert!(editor.undo() && editor.undo() && editor.undo() && editor.undo());
    assert_eq!(editor.project.kjk.lights[0].at, [4.0, 5.0, 2.5]);

    let area = KjkArea {
        lights: lights.clone(),
        ..KjkArea::default()
    };
    assert_eq!(KjkArea::parse(&area.write()).unwrap(), area);
    let mut installed = editor.project.clone();
    installed.kjk = area.clone();
    assert!(installed.own_kjk().lights.is_empty());
    println!(
        "{} lights written for danm13, the rest of the file kept",
        lights.len()
    );
}

/// A project's changes to the navigation mesh (`level_edit::nav`,
/// proposed 2026-11-20, awaiting approval), on a floor the test makes: a
/// square 4 m on a side, of two triangles. A blocker 1 m square over its
/// middle cuts the floor along its outline and leaves out the part inside
/// it: the floor left is 15 square metres, and no face's middle lies
/// inside the blocker. A walkable box and a floor box each add their top's
/// two triangles. A floor box far off is an island of its own in the mesh
/// baked from them. A blocker 3 m above the floor leaves it whole. Only
/// solid and walkable boxes join the collision. Roles read back from
/// `kjk-area.toml` as written, and a solid box is written as before boxes
/// had roles. No installs.
#[test]
fn level_edit_nav_edits() {
    use level_edit::{BoxRole, CollisionBox, KjkArea, Project, git, nav};

    let floor = vec![
        [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0]],
        [[0.0, 0.0, 0.0], [4.0, 4.0, 0.0], [0.0, 4.0, 0.0]],
    ];
    let area = |faces: &[[[f32; 3]; 3]]| -> f32 {
        faces
            .iter()
            .map(|[a, b, c]| {
                ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() * 0.5
            })
            .sum()
    };
    let shape = |name: &str, centre: [f32; 3], size: [f32; 3], role: BoxRole| CollisionBox {
        name: name.into(),
        centre,
        size,
        yaw: 0.0,
        role,
    };
    let blocker = shape("post", [2.0, 2.0, 1.0], [1.0, 1.0, 2.0], BoxRole::NavBlock);
    let cut = nav::edited(floor.clone(), std::slice::from_ref(&blocker));
    assert!(
        (area(&cut) - 15.0).abs() < 1e-3,
        "floor left {}",
        area(&cut)
    );
    assert!(cut.iter().all(|face| {
        let middle: [f32; 3] =
            std::array::from_fn(|axis| (face[0][axis] + face[1][axis] + face[2][axis]) / 3.0);
        !blocker.holds(middle)
    }));
    let high = shape("high", [2.0, 2.0, 4.0], [1.0, 1.0, 2.0], BoxRole::NavBlock);
    assert_eq!(nav::edited(floor.clone(), &[high]), floor);

    let walkable = shape("step", [1.0, 1.0, 0.25], [1.0, 1.0, 0.5], BoxRole::Walkable);
    let far = shape("far", [20.0, 20.0, 0.0], [2.0, 2.0, 0.1], BoxRole::NavFloor);
    let added = nav::edited(floor.clone(), &[walkable.clone(), far.clone()]);
    assert_eq!(added.len(), 6);
    assert_eq!(&added[2..4], &walkable.top());
    let mesh = collision::nav::NavMesh::build(&added, 0.0);
    assert!(mesh.islands >= 2, "the far floor is an island of its own");

    let kjk = KjkArea {
        boxes: vec![
            shape("wall", [0.0; 3], [1.0; 3], BoxRole::Solid),
            walkable,
            blocker,
            far,
        ],
        ..KjkArea::default()
    };
    let text = kjk.write();
    assert_eq!(
        text.matches("role = ").count(),
        3,
        "a solid box has no role line"
    );
    assert_eq!(KjkArea::parse(&text).unwrap(), kjk);
    let mut project = Project::new(
        &std::env::temp_dir().join("kjk-nav-edits"),
        "k1",
        "ebo_m12aa",
        "m12aa",
        git::empty(),
    );
    project.kjk = kjk;
    let (added, _) = level_edit::active::collision_of(&project, None);
    assert_eq!(added.hulls.len(), 2, "the solid and the walkable box");
    println!(
        "a 1 m blocker leaves {} square metres of a 16 m² floor",
        area(&cut)
    );
}

/// A room cut from a Jedi Academy level (`asset_ja::level_rooms`, proposed
/// 2026-11-26, awaiting approval), on a shape the test makes. The cut is a
/// wedge 10 metres long and 1 metre wide at its far end, 2 metres high,
/// with a margin of 0.1 metres. Its two long faces meet at 5.7 degrees, so
/// moved out by the margin they meet 2 metres beyond the wedge's tip, not
/// 0.1. A point 1 metre beyond the tip is in the room, and a triangle
/// there is cut into the room too: the two used to disagree, and the
/// triangle was left to the rest of the level. 2.5 metres beyond the tip,
/// both give the rest of the level. A square room's margin is as it was:
/// 0.05 metres outside a wall is in the room and 0.2 metres is not. No
/// installs.
#[test]
fn ja_room_cut_sharp_corner() {
    use asset_ja::level_rooms::{Cut, REST, RoomCuts, Shape};
    let room = |points: &[[f32; 3]]| {
        RoomCuts {
            names: vec![REST.to_string(), "room".to_string()],
            cuts: vec![Cut {
                room: 1,
                shape: Shape {
                    points: points.to_vec(),
                    up: 2.0,
                    down: 0.0,
                    margin: 0.1,
                },
            }],
        }
        .cutter()
    };
    // A small triangle at `at`, level, and the rooms its pieces are in.
    let rooms_of = |cutter: &asset_ja::level_rooms::Cutter, at: [f32; 3]| -> Vec<usize> {
        let [x, y, z] = at;
        let triangle = [[x, y, z], [x + 0.1, y, z], [x, y + 0.03, z]];
        let mut rooms: Vec<usize> = (cutter.pieces(triangle).iter())
            .map(|(room, _)| *room)
            .collect();
        rooms.sort_unstable();
        rooms.dedup();
        rooms
    };

    let wedge = room(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 1.0, 0.0]]);
    let beyond = [-1.0, -0.05, 1.0];
    assert_eq!(
        wedge.room_at(beyond),
        1,
        "1 m beyond the tip is in the room"
    );
    assert_eq!(rooms_of(&wedge, beyond), [1], "and so is a triangle there");
    let far = [-2.5, -0.05, 1.0];
    assert_eq!(wedge.room_at(far), 0, "2.5 m beyond the tip is not");
    assert_eq!(rooms_of(&wedge, far), [0]);
    // Inside the wedge itself, as before.
    assert_eq!(wedge.room_at([9.0, 0.4, 1.0]), 1);
    assert_eq!(rooms_of(&wedge, [9.0, 0.4, 1.0]), [1]);

    let square = room(&[
        [0.0, 0.0, 0.0],
        [4.0, 0.0, 0.0],
        [4.0, 4.0, 0.0],
        [0.0, 4.0, 0.0],
    ]);
    assert_eq!(square.room_at([4.05, 2.0, 1.0]), 1);
    assert_eq!(rooms_of(&square, [3.98, 2.0, 1.0]), [1]);
    assert_eq!(square.room_at([4.2, 2.0, 1.0]), 0);
    assert_eq!(rooms_of(&square, [4.2, 2.0, 1.0]), [0]);
    eprintln!("a wedge's sharp corner and a square room cut triangles as they hold points");
}

/// The doors of a Jedi Academy level (`asset_ja::movers`, proposed
/// 2026-11-26, awaiting approval), on a level the test makes. A door whose
/// model is built round an origin stands at the origin, where the level
/// draws it: its foot is the middle of its model moved by the origin. It
/// used to stand where its model lies, near the level's zero point. A door
/// without an origin stands where its model lies, as before. Two parts of
/// one team are one door, named by the first name either part has, and
/// open from the start when either part is. No installs.
#[test]
fn ja_door_origin_and_team() {
    use fmt_ja::bsp::{Bsp, Entity, Model};
    let model = |min: [f32; 3], max: [f32; 3]| Model {
        min,
        max,
        surfaces: (0, 0),
        brushes: (0, 0),
    };
    let entity = |pairs: &[(&str, &str)]| {
        Entity(
            pairs
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        )
    };
    let bsp = Bsp {
        models: vec![
            model([-4096.0; 3], [4096.0; 3]),
            // Built round its origin, 16 wide, 64 across and 96 high.
            model([-8.0, -32.0, 0.0], [8.0, 32.0, 96.0]),
            // At its own place.
            model([100.0, -32.0, 0.0], [116.0, 32.0, 96.0]),
            // The two halves of a gate.
            model([300.0, 0.0, 0.0], [316.0, 64.0, 96.0]),
            model([300.0, 64.0, 0.0], [316.0, 128.0, 96.0]),
        ],
        entities: vec![
            entity(&[("classname", "worldspawn")]),
            entity(&[
                ("classname", "func_door"),
                ("model", "*1"),
                ("origin", "500 200 16"),
            ]),
            entity(&[("classname", "func_door"), ("model", "*2")]),
            entity(&[
                ("classname", "func_door"),
                ("model", "*3"),
                ("team", "gate"),
            ]),
            entity(&[
                ("classname", "func_door"),
                ("model", "*4"),
                ("team", "gate"),
                ("targetname", "the_gate"),
                ("spawnflags", "1"),
            ]),
        ],
        ..Bsp::default()
    };
    let movers = asset_ja::movers::movers(&bsp);
    let doors = asset_ja::movers::doors(&movers);
    assert_eq!(doors.len(), 3, "{doors:?}");
    assert_eq!(
        doors[0].foot(),
        [500.0, 200.0, 16.0],
        "a door round an origin"
    );
    assert_eq!(
        (doors[0].min, doors[0].max),
        ([492.0, 168.0, 16.0], [508.0, 232.0, 112.0])
    );
    assert_eq!(
        doors[1].foot(),
        [108.0, 0.0, 0.0],
        "a door at its own place"
    );
    let gate = doors[2];
    assert_eq!(gate.parts.len(), 2);
    assert_eq!(gate.name, "the_gate");
    assert!(gate.starts_open);
    assert_eq!(gate.foot(), [308.0, 64.0, 0.0]);
    eprintln!("3 doors: one round its origin, one at its place, one team of two");
}

/// What a Jedi Academy level's reader refuses or bounds (`fmt_ja::bsp`,
/// proposed 2026-11-26, awaiting approval), on tables the test makes. The
/// visibility table of three clusters answers for a pair inside it by the
/// pair's bit. For a cluster it has no row or no bit for, it answers that
/// nothing is seen: the cluster 8 used to be read from the next cluster's
/// row and came out as seen. A level with no table sees everything.
///
/// A light grid's cells are counted by the nearest whole number. With cells
/// 33.3 wide in a world from -1340 to 1040, the grid has 72 cells along
/// that axis. Worked out, the 71 steps between its first and last point
/// come to 70.99999, and cut off that gave 71 cells.
///
/// A level whose brush, or whose brush's side, names a shader it lacks is
/// refused, as one whose surface does. A level of one brush with its
/// shader passes. No installs.
#[test]
fn ja_level_bounds() {
    use fmt_ja::bsp::{Brush, BrushSide, Bsp, Plane, Shader, Visibility, grid_layout};
    let level = |brush_shader: u32, side_shader: u32| Bsp {
        shaders: vec![Shader {
            name: "textures/probe/wall".into(),
            surface_flags: 0,
            content_flags: 0,
        }],
        planes: vec![Plane {
            normal: [0.0, 0.0, 1.0],
            dist: 0.0,
        }],
        brushes: vec![Brush {
            sides: (0, 1),
            shader: brush_shader,
        }],
        brush_sides: vec![BrushSide {
            plane: 0,
            shader: side_shader,
        }],
        ..Bsp::default()
    };
    assert_eq!(level(0, 0).checked(), Ok(()));
    let refused = |level: Bsp| level.checked().err().map(|error| error.to_string());
    assert!(
        refused(level(1, 0)).is_some_and(|why| why.contains("brush 0 names shader 1")),
        "a brush's shader"
    );
    assert!(
        refused(level(0, 7)).is_some_and(|why| why.contains("a brush side names a shader")),
        "a brush side's shader"
    );
    let (_, cells) = grid_layout(
        [33.3, 64.0, 128.0],
        [-1340.0, 0.0, 0.0],
        [1040.0, 640.0, 1280.0],
    );
    assert_eq!(
        cells,
        [72, 11, 11],
        "the light grid's cells along each axis"
    );
    // Cluster 0 sees itself, cluster 1 sees all three, cluster 2 itself.
    let table = Visibility {
        clusters: 3,
        row_bytes: 1,
        rows: vec![0b001, 0b111, 0b100],
    };
    assert!(table.sees(0, 0) && table.sees(1, 2) && table.sees(2, 2));
    assert!(!table.sees(0, 1) && !table.sees(2, 0));
    assert!(
        !table.sees(0, 8),
        "a cluster past the row's end is not seen"
    );
    assert!(!table.sees(0, 3) && !table.sees(3, 0) && !table.sees(usize::MAX, 0));
    assert!(
        Visibility::default().sees(7, 9),
        "no table: everything is seen"
    );
    eprintln!("a visibility table of 3 clusters answers inside its rows alone");
}

/// A model as kjk writes one for a room it builds (`fmt_odyssey::mdl::written`,
/// proposed 2026-11-27, awaiting approval), on meshes the test makes. A
/// model of two meshes reads back with both, each with its texture and its
/// corners. The mesh that names a lightmap reads back as lightmapped, and
/// the mesh that names none does not: it used to be marked as lightmapped
/// too. A mesh whose texture's name is not ASCII is refused, and so are
/// 65,535 meshes, one more than a model can number.
///
/// The model's lightmap takes a new name of 16 characters, and one of 17 is
/// refused, as a resource's name is. The model is moved and turned. With
/// its root claiming 5,000 nodes under it, more than the 4,096 a model is
/// moved with, it is refused by both: the nodes past 4,096 used to be left
/// where they were without a word. No installs.
#[test]
fn room_model_written() {
    use fmt_odyssey::mdl::{Model, WrittenMesh, relit, shifted, turned, written};
    let mesh = |name: &str, texture: &str, lightmap: &str| WrittenMesh {
        name: name.to_string(),
        texture: texture.to_string(),
        lightmap: lightmap.to_string(),
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        uv2: vec![[0.25, 0.25], [0.75, 0.25], [0.25, 0.75]],
        triangles: vec![[0, 1, 2]],
        material: 4,
        transparency_hint: 0,
    };
    let (mdl, mdx) = written(
        "room",
        &[
            mesh("room_0", "wall", "jl0123456789abcd"),
            mesh("room_1", "floor", ""),
        ],
    )
    .unwrap();
    let model = Model::parse(&mdl, &mdx).unwrap();
    let read: Vec<(String, String, bool, usize)> = (model.root.children.iter())
        .filter_map(|node| {
            let mesh = node.mesh.as_ref()?;
            Some((
                node.name.clone(),
                mesh.textures[0].clone(),
                mesh.lightmapped,
                mesh.positions.len(),
            ))
        })
        .collect();
    assert_eq!(
        read,
        [
            ("room_0".to_string(), "wall".to_string(), true, 3),
            ("room_1".to_string(), "floor".to_string(), false, 3),
        ]
    );
    let refused =
        |meshes: &[WrittenMesh]| written("room", meshes).err().map(|error| error.to_string());
    assert!(
        refused(&[mesh("room_0", "w\u{e4}nde", "")]).is_some_and(|why| why.contains("not ASCII")),
        "a texture's name that is not ASCII"
    );
    assert!(
        refused(&vec![WrittenMesh::default(); 65_535])
            .is_some_and(|why| why.contains("more than a model can number")),
        "65,535 meshes"
    );
    let named = |new: &str| relit(&mdl, &|_| Some(new.to_string())).map(|(_, names)| names);
    assert_eq!(
        named("lm0123456789abcd").ok(),
        Some(vec!["jl0123456789abcd".to_string()]),
        "a lightmap renamed to 16 characters"
    );
    assert!(named("lm0123456789abcde").is_err(), "17 characters");
    assert!(shifted(&mdl, [1.0, 2.0, 3.0]).is_ok() && turned(&mdl, (1.0, 0.0)).is_ok());
    // The root's count of the nodes under it, after the 12 bytes of the
    // file's header: the root's place is at 40, and its count at 48 of it.
    let root = u32::from_le_bytes(mdl[52..56].try_into().unwrap()) as usize;
    let mut damaged = mdl.clone();
    damaged[12 + root + 48..12 + root + 52].copy_from_slice(&5000u32.to_le_bytes());
    for moved in [
        shifted(&damaged, [1.0, 2.0, 3.0]),
        turned(&damaged, (1.0, 0.0)),
    ] {
        let why = moved.err().map(|error| error.to_string());
        assert!(
            why.as_ref()
                .is_some_and(|why| why.contains("5000 nodes under a root")),
            "{why:?}"
        );
    }
    eprintln!("a model of 2 meshes reads back, one of them lightmapped");
}

/// The names a level editor project's file gives (`level_edit::Project`,
/// proposed 2026-11-27, awaiting approval), on a project the test makes.
/// A name becomes part of a path, so a `project.toml` whose level, area or
/// listed level or area has `..`, a separator or a drive in its name is
/// refused when the project is opened. A save does not delete a file
/// outside the folder that the file on disk lists among the areas it used
/// to change. A bake is neither kept nor dropped for a level so named, and
/// the folder it would have removed stays. A Jedi Academy level named with
/// `..\` keeps its rooms' file in the project's own folder.
///
/// A text is written into the file as TOML quotes it. A new map's title
/// with a non-breaking space, a zero-width space, a soft hyphen, a zero
/// byte, a quote, a backslash and a line break reads back the same from the
/// saved project.
///
/// A path that a command of the editor's agent link names is kept to the
/// folders it may use. A file that is not there yet is taken when it lies
/// inside. The folder beside, a way out through `..` and a folder whose
/// name only starts the same are refused. A bake entry's levels file is a
/// plain name inside the light data, not a full path or one with `..`.
///
/// A script's file is made from its name. The games' own names give a file
/// in the folder, those of KOTOR 1 with `+`, `-` and `!` among them. A
/// name with a separator, a dot or a drive, an empty name and a name of 17
/// characters give none.
///
/// A project with a template or a conversation whose name holds a
/// separator or a drive, or is empty, is not saved, and no file is written
/// where the name leads. No installs.
#[test]
fn level_edit_file_names() {
    use level_edit::{Project, git, ja_rooms, lighting};

    let root = std::env::temp_dir().join(format!("kjk-level-edit-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = root.join("project");
    let project = Project::new(&folder, "k1", "ebo_m12aa", "m12aa", git::empty());
    project.save("test").unwrap();
    let file = folder.join("project.toml");
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(Project::open(&folder).is_ok());

    // Opened, a name that leaves the folder is refused.
    let refused = |text: String| {
        std::fs::write(&file, text).unwrap();
        Project::open(&folder)
            .err()
            .is_some_and(|why| why.contains("Invalid file name"))
    };
    let lines = [
        ("module = \"ebo_m12aa\"", "module = \"../x\""),
        ("module = \"ebo_m12aa\"", "module = \"..\""),
        ("area = \"m12aa\"", "area = \"a/b\""),
        ("area = \"m12aa\"", "area = 'c:\\x'"),
        ("area = \"m12aa\"", "area = \"\""),
    ];
    for (line, bad) in lines {
        assert!(saved.contains(line), "{saved}");
        assert!(refused(saved.replace(line, bad)), "{bad}");
    }
    for list in [
        "others = [[\"m\", \"../outside\"]]\n",
        "levels = [[\"../m\", \"x\"]]\n",
    ] {
        assert!(refused(format!("{saved}{list}")), "{list}");
    }

    // Saved over a file that lists an area outside the folder, nothing
    // outside is deleted.
    let outside = root.join("outside.git");
    std::fs::write(&outside, b"kept").unwrap();
    std::fs::write(
        &file,
        format!("{saved}others = [[\"m\", \"../outside\"]]\n"),
    )
    .unwrap();
    project.save("test").unwrap();
    assert!(outside.is_file(), "a file outside the project's folder");
    assert!(Project::open(&folder).is_ok());

    // A bake of a level so named is neither kept nor dropped.
    let victim = root.join("victim");
    std::fs::create_dir_all(&victim).unwrap();
    std::fs::write(victim.join("kept.txt"), b"kept").unwrap();
    let from = root.join("baked");
    std::fs::create_dir_all(&from).unwrap();
    std::fs::write(from.join("a.png"), b"png").unwrap();
    for level in ["../../victim", "..", "a/b", ""] {
        assert!(lighting::drop_bake(&folder, level).is_err(), "{level:?}");
        assert!(
            lighting::keep_bake(&folder, level, &from).is_err(),
            "{level:?}"
        );
    }
    assert!(victim.join("kept.txt").is_file() && folder.join("project.toml").is_file());
    // A level rightly named keeps and drops its bake as before.
    assert_eq!(lighting::keep_bake(&folder, "ebo_m12aa", &from), Ok(1));
    assert_eq!(lighting::drop_bake(&folder, "ebo_m12aa"), Ok(true));

    // A Jedi Academy level's rooms stay in the project's folder.
    for level in ["maps/mp/ffa3.bsp", "maps/..\\..\\x.bsp", "c:\\x"] {
        let rooms = ja_rooms::path(&folder, level);
        assert_eq!(
            rooms.parent(),
            Some(folder.join(ja_rooms::FOLDER).as_path()),
            "{level:?}"
        );
    }
    assert!(ja_rooms::path(&folder, "maps/mp/ffa3.bsp").ends_with("mp-ffa3.toml"));

    // A text is written as TOML quotes it, so the file reads back. A new
    // map's title with a non-breaking space, a zero-width space, a soft
    // hyphen, a zero byte, a quote, a backslash and a line break is the
    // same once the project is saved and opened again. Rust's own quoting
    // wrote four of those in a form TOML does not read.
    assert_eq!(level_edit::quoted("a\u{a0}b"), "\"a\u{a0}b\"");
    assert_eq!(level_edit::quoted("a\0b\u{1b}"), "\"a\\u0000b\\u001B\"");
    assert_eq!(
        level_edit::quoted("say \"hi\"\\\n"),
        "\"say \\\"hi\\\"\\\\\\n\""
    );
    let title = "The\u{a0}yard\u{200b} of\u{ad} \"Dan\\tooine\"\0\nby night";
    let yard = root.join("yard");
    let map = Project::new_map(
        &yard,
        "k1",
        "kje_yard",
        title,
        (
            "danm14aa",
            fmt_odyssey::gff::Gff {
                file_type: *b"ARE ",
                root: git::empty().root,
            },
            &git::empty(),
        ),
    )
    .unwrap();
    map.save("made \"by\" c:\\kjk\u{a0}test").unwrap();
    let opened = Project::open(&yard);
    assert_eq!(
        opened
            .as_ref()
            .map(|project| project.map.as_ref().map(|map| map.title.as_str())),
        Ok(Some(title)),
        "{:?}",
        opened.as_ref().err()
    );

    // A path a command of the editor's agent link names is kept to the
    // folders it may use (`level_edit::inside`). A file or a folder that
    // is not there yet is taken when it lies inside. The folder beside,
    // a way out through `..`, and a folder whose name only starts the
    // same are refused.
    let home = root.join("home");
    std::fs::create_dir_all(home.join("exports")).unwrap();
    let roots = vec![home.clone()];
    for within in [
        home.clone(),
        home.join("clip.txt"),
        home.join("exports").join("new").join("deep"),
        home.join("exports").join("..").join("clip.txt"),
    ] {
        let found = level_edit::inside(&within, &roots);
        assert!(found.is_ok(), "{}: {found:?}", within.display());
    }
    for outside in [
        root.clone(),
        root.join("other.txt"),
        root.join("home2").join("clip.txt"),
        home.join("..").join("other.txt"),
        home.join("new").join("..").join("..").join("other.txt"),
    ] {
        let found = level_edit::inside(&outside, &roots);
        assert!(found.is_err(), "{}: {found:?}", outside.display());
    }
    // A bake entry's levels file is named inside the light data by plain
    // names. A full path and a `..` are not such a name.
    use level_edit::levels::plain_file;
    assert!(plain_file("levels/danm13.txt") && plain_file("danm13.txt"));
    for wrong in [
        "",
        "../danm13.txt",
        "levels/../../danm13.txt",
        "/levels/danm13.txt",
    ] {
        assert!(!plain_file(wrong), "{wrong:?}");
    }
    // The bake and Publish take an entry's levels file through
    // `BakeEntry::levels_file`. It gives a plain name, nothing for an
    // entry that names no file, and an error for a name that leads out
    // of the light data. The bake used to read such a file.
    use level_edit::levels::bake_entry;
    let named =
        |file: &str| bake_entry(&format!("[modules.danm13]\nlevels = '{file}'\n"), "danm13");
    assert_eq!(
        named("levels/danm13.txt").levels_file(),
        Ok(Some("levels/danm13.txt"))
    );
    assert_eq!(bake_entry("", "danm13").levels_file(), Ok(None));
    // A drive leads out of the folder on Windows alone. On Linux and macOS
    // `c:\notes.txt` is one plain file name.
    let mut outside = vec!["../../notes.txt", "/etc/passwd"];
    if cfg!(windows) {
        outside.push("c:\\notes.txt");
    }
    for wrong in outside {
        let why = named(wrong).levels_file().unwrap_err();
        assert!(why.contains("inside the light data folder"), "{why}");
    }
    // A template or a conversation is written as a file of its name. One
    // whose name is not one file of the folder is not saved, and no file
    // is written where the name leads.
    for name in ["../../x", "..\\..\\x", "c:x", ""] {
        let deep = root.join("deep").join("in").join("escaping");
        let mut escaping = Project::new(&deep, "k1", "ebo_m12aa", "m12aa", git::empty());
        (escaping.templates).insert(
            name.to_string(),
            level_edit::template::Template {
                restype: fmt_odyssey::ResType::UTP,
                from: String::new(),
                gff: git::empty(),
            },
        );
        let why = escaping.save("test").unwrap_err();
        assert!(
            why.contains("Invalid template or conversation name"),
            "{name:?}: {why}"
        );
        let mut talking = Project::new(&deep, "k1", "ebo_m12aa", "m12aa", git::empty());
        talking.conversations.insert(name.to_string(), git::empty());
        let why = talking.save("test").unwrap_err();
        assert!(
            why.contains("Invalid template or conversation name"),
            "{name:?}: {why}"
        );
    }
    assert!(!root.join("deep").join("x.utp").exists());
    assert!(!root.join("deep").join("x.dlg").exists());
    // A script's file is made from its name (`level_edit::scripts::file`).
    // The games' own names give a file in the folder, those of KOTOR 1
    // with `+`, `-` and `!` among them. A name with a separator, a dot or a
    // drive, an empty name and a name of 17 characters give none.
    use level_edit::scripts::file as script_file;
    for name in [
        "kje_hello",
        "k_hmis_talk0+",
        "k_hmis_talk6-8",
        "k_pkor_!knexcav",
        "K_PDAN_13",
    ] {
        let made = script_file(&home, name, "nss");
        assert_eq!(made, Some(home.join(format!("{name}.nss"))), "{name}");
    }
    assert_eq!(
        script_file(&home, "kje_hello", "ndb"),
        Some(home.join("kje_hello.ndb"))
    );
    for wrong in [
        "",
        "..",
        "../other",
        "..\\..\\x",
        "a/b",
        "c:x",
        "a.b",
        "a b",
        "-\"",
        "seventeen_letters",
    ] {
        assert_eq!(script_file(&home, wrong, "nss"), None, "{wrong:?}");
        assert_eq!(script_file(&home, wrong, "ncs"), None, "{wrong:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
    eprintln!("a project's file names no file outside its folder");
}

/// What the level editor's agent link may do (`level_edit::agent_link`,
/// proposed 2026-12-10, awaiting approval), in folders the test makes. The
/// link refuses the commands that decide for the person, keeps each
/// command's paths to the folders of its use, and sets aside the lines
/// written while it was off. No installs.
#[test]
fn agent_link_limits() {
    use level_edit::agent_link::{self, Folders, Use};
    use std::path::PathBuf;

    // Each line, and whether the link refuses it.
    let lines = [
        ("ui confirm save", true),
        ("ui confirm discard", true),
        ("ui confirm cancel", true),
        ("recover", true),
        ("recover discard", true),
        ("keys set undo ctrl+z", true),
        ("keys clear undo", true),
        ("keys reset", true),
        ("keys reset undo", true),
        ("ui quit", false),
        ("ui file open", false),
        ("ui file level danm14aa", false),
        ("ui file new yard", false),
        ("ui keys", false),
        ("recover write", false),
        ("keys", false),
        ("bake drop", false),
        ("play lighting", false),
        ("select MetalBox", false),
    ];
    for (line, refused) in lines {
        let words: Vec<&str> = line.split(' ').collect();
        assert_eq!(agent_link::refusal(&words).is_some(), refused, "{line}");
    }

    let root = std::env::temp_dir().join(format!("kjk-agent-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("kjk");
    let link = home.join("editor-link");
    let project = home.join("projects").join("yard");
    let exports = home.join("exports");
    let bakes = root.join("checkout").join("target").join("light-kinds");
    for folder in [&link, &project, &exports.join("yard"), &bakes] {
        std::fs::create_dir_all(folder).unwrap();
    }
    let folders = Folders {
        link: Some(link.clone()),
        project: Some(project.clone()),
        exports: Some(exports.clone()),
        bakes: Some(bakes.clone()),
    };
    // Each use, the paths it may use, and the paths it may not.
    let uses: [(Use, Vec<PathBuf>, Vec<PathBuf>); 4] = [
        (
            Use::Write,
            vec![link.join("clip.txt"), link.join("new").join("clip.txt")],
            vec![
                project.join("clip.txt"),
                home.join("settings.json"),
                exports.join("yard").join("clip.txt"),
                link.join("..").join("settings.json"),
            ],
        ),
        (
            Use::Read,
            vec![link.join("clip.txt"), project.join("lines.txt")],
            vec![
                home.join("settings.json"),
                home.join("projects").join("other").join("a.nss"),
                home.join("saves").join("000001").join("savegame.sav"),
            ],
        ),
        (
            Use::Export,
            vec![exports.join("yard"), exports.join("new").join("deep")],
            vec![
                exports.clone(),
                exports.join("yard").join(".."),
                home.clone(),
                link.join("mod"),
                project.clone(),
            ],
        ),
        (
            Use::Bake,
            vec![
                project.join("bake"),
                bakes.join("game").join("b"),
                link.join("b"),
            ],
            vec![home.join("light-kinds"), home.join("saves")],
        ),
    ];
    for (of, allowed, refused) in uses {
        for path in allowed {
            let checked = agent_link::check(&path, of, &folders);
            assert!(checked.is_ok(), "{of:?} {}: {checked:?}", path.display());
        }
        for path in refused {
            let checked = agent_link::check(&path, of, &folders);
            let why = checked.expect_err(&format!("{of:?} {}", path.display()));
            assert!(
                why.contains("outside the folders the agent link may use"),
                "{why}"
            );
        }
    }
    // A folder that is not known allows no path.
    let unknown = Folders::default();
    assert!(agent_link::check(&link.join("clip.txt"), Use::Write, &unknown).is_err());

    // Lines written while the link was off are set aside, in place of the
    // older ones, and a leftover `inbox.taken` is removed.
    let file = |name: &str| link.join(name);
    std::fs::write(file("inbox.txt"), "ui quit\n").unwrap();
    std::fs::write(file("inbox.taken"), "select MetalBox\n").unwrap();
    std::fs::write(file("inbox-old.txt"), "older\n").unwrap();
    assert_eq!(agent_link::set_aside(&link, false), Ok(true));
    assert!(!file("inbox.txt").exists() && !file("inbox.taken").exists());
    assert_eq!(
        std::fs::read_to_string(file("inbox-old.txt")).unwrap(),
        "ui quit\n"
    );
    assert_eq!(agent_link::set_aside(&link, false), Ok(false));
    // An editor that started again to open a level keeps its inbox.
    std::fs::write(file("inbox.txt"), "select MetalBox\n").unwrap();
    std::fs::write(file("inbox.taken"), "ui quit\n").unwrap();
    assert_eq!(agent_link::set_aside(&link, true), Ok(false));
    assert!(file("inbox.txt").exists() && !file("inbox.taken").exists());
    let _ = std::fs::remove_dir_all(&root);
    eprintln!("the agent link refuses what the person decides, and paths outside its folders");
}

/// A new map in the level editor (`level_edit::map`, proposed 2026-11-20,
/// awaiting approval), on rooms and an area the test makes. A walkmesh
/// writes back to the same reading, and moved, its vertices, planes and
/// AABB boxes move with it and its edges lead nowhere. A model renamed has
/// the new name in its header and is otherwise the same. A new map's
/// project takes the base area's ARE and the GIT's area properties. The
/// editor adds two rooms, moves, copies, turns and deletes them, and moves
/// and turns the entry; deleting the entry is refused, and so is a room in
/// a project that makes no map. Saved, the module's archive
/// holds `module.ifo` with the entry, the layout with each room's copy at
/// its place, the visibility, and each room's renamed model, its MDX and
/// its walkmesh moved by how far the room moved. The ARE's rooms are the
/// copies, each a copy of the base's first room. The project reads back
/// the same map. A name with capitals or longer than 12 characters is
/// refused. No installs.
#[test]
fn level_edit_new_map() {
    use fmt_odyssey::ResType;
    use fmt_odyssey::bwm::{AabbEntry, WalkFace, Walkmesh};
    use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue};
    use level_edit::{Edit, Editor, Project, Room, Target, git, map};

    let face = |vertices: [u32; 3], distance: f32| WalkFace {
        vertices,
        material: 4,
        normal: [0.0, 0.0, 1.0],
        distance,
    };
    let walkmesh = Walkmesh {
        area: true,
        use_positions: [[0.0; 3]; 4],
        position: [0.0; 3],
        vertices: vec![
            [10.0, 20.0, 1.0],
            [12.0, 20.0, 1.0],
            [12.0, 22.0, 1.0],
            [10.0, 22.0, 1.0],
        ],
        faces: vec![face([0, 1, 2], -1.0), face([0, 2, 3], -1.0)],
        aabb: vec![AabbEntry {
            bounds: [10.0, 20.0, 1.0, 12.0, 22.0, 1.0],
            face: 0,
            word: 4,
            plane: 0,
            children: [u32::MAX, u32::MAX],
        }],
        adjacency: vec![[-1, -1, 3], [2, -1, -1]],
        edges: vec![(0, 3), (1, -1), (4, -1), (5, -1)],
        perimeters: vec![4],
        aabb_word: 0,
    };
    let bytes = walkmesh.write();
    assert_eq!(Walkmesh::parse(&bytes).unwrap(), walkmesh);
    let moved = walkmesh.moved([1.0, 2.0, 3.0]);
    assert_eq!(moved.vertices[2], [13.0, 24.0, 4.0]);
    assert_eq!(moved.faces[0].distance, -4.0);
    assert_eq!(moved.aabb[0].bounds, [11.0, 22.0, 4.0, 13.0, 24.0, 4.0]);
    assert!(moved.edges.iter().all(|(_, transition)| *transition == -1));
    assert_eq!(moved.adjacency, walkmesh.adjacency);

    let mut model = vec![0u8; 400];
    model[20..29].copy_from_slice(b"room_a\0\0\0");
    let renamed = fmt_odyssey::mdl::renamed(&model, "kjetest_01").unwrap();
    assert_eq!(&renamed[20..31], b"kjetest_01\0");
    assert_eq!(renamed[52..], model[52..]);

    let field = |label: &str, value: GffValue| GffField {
        label: label.as_bytes().to_vec(),
        value,
    };
    let are = Gff {
        file_type: *b"ARE ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![field(
                "Rooms",
                GffValue::List(vec![GffStruct {
                    id: 0,
                    fields: vec![
                        field("RoomName", GffValue::String(b"m12aa_01a".to_vec())),
                        field("EnvAudio", GffValue::Int(3)),
                    ],
                }]),
            )],
        },
    };
    let mut base_git = git::empty();
    base_git.root.fields.push(field(
        "AreaProperties",
        GffValue::Struct(Box::new(GffStruct {
            id: 100,
            fields: vec![field("MusicDay", GffValue::Int(7))],
        })),
    ));
    let folder = std::env::temp_dir().join(format!("kjk-new-map-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let made = |name: &str| {
        Project::new_map(
            &folder,
            "k1",
            name,
            "Test map",
            ("ebo_m12aa", are.clone(), &base_git),
        )
    };
    assert!(made("Bad").is_err());
    assert!(made("thirteenchars").is_err());
    let project = made("kjetest").unwrap();
    assert_eq!(
        project.git.root.get("AreaProperties"),
        base_git.root.get("AreaProperties")
    );
    let mut editor = Editor::new(project);
    let room = |model: &str, from: [f32; 3], position: [f32; 3]| Room {
        model: model.into(),
        from,
        position,
        yaw: 0.0,
        ja: None,
        dry: false,
    };
    editor
        .apply(Edit::AddRoom(room("room_a", [11.0, 21.0, 0.0], [0.0; 3])))
        .unwrap();
    editor
        .apply(Edit::AddRoom(room("room_b", [0.0; 3], [9.0, 9.0, 0.0])))
        .unwrap();
    editor
        .apply(Edit::Move(Target::Room(1), [4.0, 0.0, 0.0]))
        .unwrap();
    editor.apply(Edit::Duplicate(Target::Room(0))).unwrap();
    assert_eq!(editor.selected, Some(Target::Room(2)));
    editor.apply(Edit::Delete(Target::Room(2))).unwrap();
    // A room of the map keeps the weather out by a mark of its own, set
    // without a save between. The map's ARE still lists its base's rooms
    // then, where the mark could not be set.
    let dry = |room: &str, dry: bool| Edit::Area {
        change: level_edit::settings::AreaChange::DryRoom(room.into(), dry),
        base: None,
    };
    editor.apply(dry("kjetest_02", true)).unwrap();
    let marks = |editor: &Editor| -> Vec<bool> {
        let map = editor.project.map.as_ref().unwrap();
        map.rooms.iter().map(|room| room.dry).collect()
    };
    assert_eq!(marks(&editor), [false, true]);
    assert!(editor.apply(dry("kjetest_09", true)).is_err());
    editor.apply(dry("kjetest_02", false)).unwrap();
    assert_eq!(marks(&editor), [false, false]);
    // A room turns, by its yaw (turned in its copy, `level_edit_turned_rooms`).
    editor.apply(Edit::Turn(Target::Room(0), 90.0)).unwrap();
    assert_eq!(editor.project.map.as_ref().unwrap().rooms[0].yaw, 90.0);
    assert!(editor.undo());
    assert_eq!(editor.project.map.as_ref().unwrap().rooms[0].yaw, 0.0);
    assert!(editor.apply(Edit::Delete(Target::Entry)).is_err());
    editor
        .apply(Edit::Move(Target::Entry, [1.0, 1.0, 1.0]))
        .unwrap();
    editor.apply(Edit::Turn(Target::Entry, 90.0)).unwrap();
    let before = editor.project.map.clone();
    assert!(editor.undo() && editor.undo());
    assert_eq!(editor.project.map.as_ref().unwrap().entry, [0.0; 3]);
    assert!(editor.redo() && editor.redo());
    assert_eq!(editor.project.map, before);
    // The entry point selected with a room and turned a quarter round a
    // point: it goes round the point and faces a quarter on, as the room
    // does. Its facing used to stay.
    editor.select_all(vec![Target::Entry, Target::Room(1)]);
    editor
        .apply_many(editor.turns_round([0.0, 1.0, 0.0], 90.0, (1.0, 0.0)))
        .unwrap();
    let turned = editor.project.map.as_ref().unwrap();
    assert_eq!(
        (turned.entry, turned.entry_facing),
        ([0.0, 2.0, 1.0], 180.0)
    );
    assert_eq!(turned.rooms[1].yaw, 90.0);
    assert!(editor.undo());
    assert_eq!(editor.project.map, before);
    editor.select(None, false);
    let rooms = editor.project.map.as_ref().unwrap().rooms.clone();
    assert_eq!(rooms.len(), 2);
    assert_eq!(rooms[1].position, [4.0, 0.0, 0.0]);

    let read = |name: &str, restype: ResType| match (name, restype) {
        ("room_a" | "room_b", ResType::MDL) => Some(model.clone()),
        ("room_a" | "room_b", ResType::MDX) => Some(vec![7; 16]),
        ("room_a" | "room_b", ResType::WOK) => Some(bytes.clone()),
        _ => None,
    };
    editor.save_with("approved test", &read).unwrap();
    let archive = std::fs::read(folder.join("modules").join("kjetest.mod")).unwrap();
    let erf = fmt_odyssey::erf::Erf::parse(&archive).unwrap();
    let file = |resref: &str, restype: ResType| {
        let entry = erf
            .entries
            .iter()
            .find(|entry| entry.resref == resref && entry.restype == restype)
            .unwrap_or_else(|| panic!("{resref}.{restype} in the archive"));
        archive[entry.offset as usize..(entry.offset + entry.size) as usize].to_vec()
    };
    assert_eq!(
        erf.entries.len(),
        9,
        "ifo, lyt, vis and two rooms' three files"
    );
    let ifo = Gff::parse(&file("module", ResType::IFO)).unwrap();
    assert_eq!(
        ifo.root.resref("Mod_Entry_Area").as_deref(),
        Some("kjetest")
    );
    assert_eq!(ifo.root.float("Mod_Entry_X"), Some(1.0));
    assert!(ifo.root.float("Mod_Entry_Dir_Y").unwrap() > 0.99);
    let layout = fmt_odyssey::lyt::Layout::parse(&file("kjetest", ResType::LYT)).unwrap();
    let placed: Vec<(String, [f32; 3])> = layout
        .rooms
        .iter()
        .map(|room| (room.model.clone(), room.position))
        .collect();
    assert_eq!(
        placed,
        vec![
            ("kjetest_01".to_string(), [0.0; 3]),
            ("kjetest_02".to_string(), [4.0, 0.0, 0.0])
        ]
    );
    let vis = fmt_odyssey::vis::Visibility::parse(&file("kjetest", ResType::VIS));
    assert_eq!(vis.rooms.len(), 2);
    assert_eq!(&file("kjetest_01", ResType::MDL)[20..31], b"kjetest_01\0");
    assert_eq!(file("kjetest_02", ResType::MDX), vec![7; 16]);
    let first = Walkmesh::parse(&file("kjetest_01", ResType::WOK)).unwrap();
    assert_eq!(first.vertices[0], [-1.0, -1.0, 1.0]);
    let second = Walkmesh::parse(&file("kjetest_02", ResType::WOK)).unwrap();
    assert_eq!(second.vertices[0], [14.0, 20.0, 1.0]);
    let are_bytes = std::fs::read(folder.join("kjetest.are")).unwrap();
    let saved_are = Gff::parse(&are_bytes).unwrap();
    let names: Vec<(Option<String>, Option<i64>)> = saved_are
        .root
        .list("Rooms")
        .iter()
        .map(|room| {
            (
                room.bytes("RoomName")
                    .map(|name| String::from_utf8_lossy(name).into_owned()),
                room.int("EnvAudio"),
            )
        })
        .collect();
    assert_eq!(
        names,
        vec![
            (Some("kjetest_01".into()), Some(3)),
            (Some("kjetest_02".into()), Some(3))
        ]
    );
    let read_back = Project::open(&folder).unwrap();
    assert_eq!(read_back.map.as_ref().map(|map| &map.rooms), Some(&rooms));
    assert_eq!(
        read_back.map.as_ref().map(|map| map.entry_facing),
        Some(90.0)
    );
    assert_eq!(map::room_name("kjetest", 11), "kjetest_12");

    let mut plain = Editor::new(Project::new(
        &folder,
        "k1",
        "ebo_m12aa",
        "m12aa",
        git::empty(),
    ));
    assert!(
        plain
            .apply(Edit::AddRoom(room("room_a", [0.0; 3], [0.0; 3])))
            .is_err()
    );
    let _ = std::fs::remove_dir_all(&folder);
    println!(
        "a new map of 2 rooms: {} files in its module",
        erf.entries.len()
    );
}

/// A `--cmds` script's `edit` command keeps a part in double quotes as one
/// word, spaces and all, and a `;` inside quotes does not end the
/// command. A reply "Who are you?" used to come out as three replies.
/// The parser's crate builds Bevy, so the test needs `--features rig`.
#[cfg(feature = "rig")]
#[test]
fn console_edit_quoted_words() {
    let script = r#"wait 2f; edit conversation tst replies line 2 "Who are you?" "Leave; now." ""; screenshot"#;
    let commands = console::parse(script).unwrap();
    assert_eq!(commands.len(), 3, "{commands:?}");
    let words = [
        "conversation",
        "tst",
        "replies",
        "line",
        "2",
        "Who are you?",
        "Leave; now.",
        "",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(commands[1], console::Command::Edit(words));
    // Shown as written, with the quotes back.
    assert_eq!(
        commands[1].to_string(),
        r#"edit conversation tst replies line 2 "Who are you?" "Leave; now." """#
    );
    // A command with no quotes reads as before.
    let plain = console::parse("edit select creature 0").unwrap();
    assert_eq!(
        plain[0],
        console::Command::Edit(["select", "creature", "0"].map(String::from).to_vec())
    );
    // A quote that is opened and never closed is an error that names its
    // command. The rest of the script used to become part of that command.
    let open = console::parse(
        "wait 2f; edit conversation tst replies line 2 \"Who are you?; screenshot\nquit",
    )
    .unwrap_err();
    assert_eq!(open.index, 2, "{open}");
    assert_eq!(
        open.text,
        "edit conversation tst replies line 2 \"Who are you?; screenshot"
    );
    assert!(open.reason.contains("double quote"), "{open}");
}

/// A new map's room turned by any angle (`docs/LEVEL-EDIT.md`, "New maps"):
/// its walkmesh turned round its old place and moved, a point found on the
/// same face before and after, the AABB tree's boxes round their faces
/// again; its model turned in a copy (`fmt_odyssey::mdl::turned`), on a
/// model the test makes; a packed orientation that reads back; and the
/// room's yaw kept by the map's file. No installs.
#[test]
fn level_edit_turned_rooms() {
    use fmt_odyssey::bwm::{AabbEntry, WalkFace, Walkmesh};
    use level_edit::Room;
    use level_edit::map::NewMap;

    // A square 2 m wide from (0, 0) with two faces, and a tree of a root
    // and two leaves.
    let face = |vertices: [u32; 3]| WalkFace {
        vertices,
        material: 4,
        normal: [0.0, 0.0, 1.0],
        distance: 0.0,
    };
    let leaf = |face: i32| AabbEntry {
        bounds: [0.0; 6],
        face,
        word: 0,
        plane: 0,
        children: [u32::MAX, u32::MAX],
    };
    let walkmesh = Walkmesh {
        area: true,
        use_positions: [[0.0; 3]; 4],
        position: [0.0; 3],
        vertices: vec![
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
        ],
        faces: vec![face([0, 1, 2]), face([0, 2, 3])],
        aabb: vec![
            AabbEntry {
                bounds: [0.0; 6],
                face: -1,
                word: 0,
                plane: 1,
                children: [1, 2],
            },
            leaf(0),
            leaf(1),
        ],
        adjacency: vec![[-1, -1, 1], [0, -1, -1]],
        edges: vec![(0, 7), (1, -1), (4, -1), (5, -1)],
        perimeters: vec![4],
        aabb_word: 0,
    };
    // A walkmesh's use positions, turned a quarter and placed 10 m along
    // X: the two relative ones turn and stay offsets, the two absolute ones
    // turn and move. Moved alone, the relative ones stay as they are.
    let used = Walkmesh {
        use_positions: [
            [1.0, 0.0, 0.0],
            [0.0, 2.0, 0.5],
            [5.0, 5.0, 0.0],
            [6.0, 5.0, 0.0],
        ],
        ..walkmesh.clone()
    };
    assert_eq!(
        used.turned([0.0; 3], [10.0, 0.0, 0.0], (1.0, 0.0))
            .use_positions,
        [
            [0.0, 1.0, 0.0],
            [-2.0, 0.0, 0.5],
            [5.0, 5.0, 0.0],
            [5.0, 6.0, 0.0]
        ],
        "a turned walkmesh's use positions"
    );
    assert_eq!(
        used.moved([10.0, 0.0, 0.0]).use_positions,
        [
            [1.0, 0.0, 0.0],
            [0.0, 2.0, 0.5],
            [15.0, 5.0, 0.0],
            [16.0, 5.0, 0.0]
        ],
        "a moved walkmesh's use positions"
    );
    // The face holding a point, by its corners (seen from above).
    let face_at = |mesh: &Walkmesh, point: [f32; 2]| {
        mesh.faces.iter().position(|face| {
            let corner = |at: usize| mesh.vertices[face.vertices[at] as usize];
            let side = |a: [f32; 3], b: [f32; 3]| {
                (b[0] - a[0]) * (point[1] - a[1]) - (b[1] - a[1]) * (point[0] - a[0])
            };
            let sides = [
                side(corner(0), corner(1)),
                side(corner(1), corner(2)),
                side(corner(2), corner(0)),
            ];
            sides.iter().all(|s| *s >= -1e-4) || sides.iter().all(|s| *s <= 1e-4)
        })
    };
    let room = Room {
        model: "room_a".into(),
        from: [1.0, 1.0, 0.0],
        position: [10.0, 20.0, 5.0],
        yaw: 90.0,
        ja: None,
        dry: false,
    };
    let turned = room.placed(&walkmesh);
    // (1.5, 0.5) is 0.5 east and 0.5 south of the room's middle; turned a
    // quarter left it is 0.5 north and 0.5 east of the new place.
    assert_eq!(face_at(&walkmesh, [1.5, 0.5]), Some(0));
    assert_eq!(face_at(&turned, [10.5, 20.5]), Some(0));
    assert_eq!(face_at(&walkmesh, [0.5, 1.5]), Some(1));
    assert_eq!(face_at(&turned, [9.5, 19.5]), Some(1));
    for (vertex, at) in
        turned
            .vertices
            .iter()
            .zip([[11.0, 19.0], [11.0, 21.0], [9.0, 21.0], [9.0, 19.0]])
    {
        assert!(
            (vertex[0] - at[0]).abs() < 1e-5 && (vertex[1] - at[1]).abs() < 1e-5,
            "{vertex:?}"
        );
        assert_eq!(vertex[2], 5.0);
    }
    for face in &turned.faces {
        let corner = turned.vertices[face.vertices[0] as usize];
        let on: f32 = (0..3)
            .map(|axis| face.normal[axis] * corner[axis])
            .sum::<f32>()
            + face.distance;
        assert!(on.abs() < 1e-4, "each corner is on its face's plane");
    }
    let root = turned.aabb[0].bounds;
    assert!(
        (root[0] - 9.0).abs() < 1e-5 && (root[3] - 11.0).abs() < 1e-5,
        "{root:?}"
    );
    assert!(
        (root[1] - 19.0).abs() < 1e-5 && (root[4] - 21.0).abs() < 1e-5,
        "{root:?}"
    );
    assert!(turned.edges.iter().all(|(_, transition)| *transition == -1));
    assert_eq!(turned.adjacency, walkmesh.adjacency);
    // Any angle: a point keeps its face, and the boxes hold their faces.
    let odd = Room {
        yaw: 37.0,
        ..room.clone()
    }
    .placed(&walkmesh);
    let (sin, cos) = collision::trig::sin_cos_deg(37.0);
    let image = |p: [f32; 2]| {
        let (x, y) = (p[0] - 1.0, p[1] - 1.0);
        [10.0 + cos * x - sin * y, 20.0 + sin * x + cos * y]
    };
    assert_eq!(face_at(&odd, image([1.5, 0.5])), Some(0));
    assert_eq!(face_at(&odd, image([0.5, 1.5])), Some(1));
    for (entry, face) in odd.aabb.iter().skip(1).zip(&odd.faces) {
        for corner in face.vertices {
            let point = odd.vertices[corner as usize];
            for (axis, value) in point.iter().enumerate() {
                assert!(entry.bounds[axis] <= value + 1e-5);
                assert!(entry.bounds[axis + 3] >= value - 1e-5);
            }
        }
    }
    // Not turned, the room's walkmesh is only moved, as before.
    let still = Room {
        yaw: 0.0,
        ..room.clone()
    }
    .placed(&walkmesh);
    assert_eq!(still, walkmesh.moved([9.0, 19.0, 5.0]));

    // A model of a root and one child, the child 1 m east of the origin
    // with a position and an orientation controller, and a box round it.
    const DATA: usize = 12;
    let mut model = vec![0u8; DATA + 700];
    let put = |model: &mut Vec<u8>, at: usize, word: u32| {
        model[DATA + at..DATA + at + 4].copy_from_slice(&word.to_le_bytes());
    };
    let float = |model: &Vec<u8>, at: usize| {
        f32::from_le_bytes(model[DATA + at..DATA + at + 4].try_into().unwrap())
    };
    put(&mut model, 40, 200); // the root node
    for (at, value) in [
        (104, -1.0f32),
        (108, -2.0),
        (112, 0.0),
        (116, 1.0),
        (120, 2.0),
        (124, 3.0),
    ] {
        put(&mut model, at, value.to_bits()); // the bounding box
    }
    put(&mut model, 200 + 44, 300); // the root's children
    put(&mut model, 200 + 48, 1);
    put(&mut model, 300, 400);
    let child = 400;
    put(&mut model, child + 16, 1.0f32.to_bits()); // its place
    put(&mut model, child + 28, 1.0f32.to_bits()); // its orientation's w
    put(&mut model, child + 56, 500); // its controller keys
    put(&mut model, child + 60, 2);
    put(&mut model, child + 68, 600); // its controller data
    put(&mut model, child + 72, 8);
    put(&mut model, 500, 8); // position: 1 row, its values from 1, 3 columns
    put(&mut model, 504, 1 << 16);
    put(&mut model, 508, 1 << 16);
    model[DATA + 512] = 3;
    put(&mut model, 516, 20); // orientation: 1 row, its values from 4, 4 columns
    put(&mut model, 520, 1 << 16);
    put(&mut model, 524, 4 << 16);
    model[DATA + 528] = 4;
    for (i, value) in [0.0f32, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0]
        .into_iter()
        .enumerate()
    {
        put(&mut model, 600 + i * 4, value.to_bits());
    }
    let turned = fmt_odyssey::mdl::turned(&model, (1.0, 0.0)).unwrap();
    let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
    let half = std::f32::consts::FRAC_1_SQRT_2;
    // The child's place in its header and its controller: 1 m north.
    assert!(near(float(&turned, child + 16), 0.0) && near(float(&turned, child + 20), 1.0));
    assert!(near(float(&turned, 604), 0.0) && near(float(&turned, 608), 1.0));
    // Its orientation: a quarter turn about Z, (w, x, y, z) in the header
    // and (x, y, z, w) in the controller.
    assert!(near(float(&turned, child + 28), half) && near(float(&turned, child + 40), half));
    assert!(near(float(&turned, 616), 0.0) && near(float(&turned, 620), 0.0));
    assert!(near(float(&turned, 624), half) && near(float(&turned, 628), half));
    // The box round the turned box, its height as it was.
    for (at, value) in [
        (104, -2.0),
        (108, -1.0),
        (112, 0.0),
        (116, 2.0),
        (120, 1.0),
        (124, 3.0),
    ] {
        assert!(
            near(float(&turned, at), value),
            "{at}: {}",
            float(&turned, at)
        );
    }
    // The root and everything else stays as it was.
    assert_eq!(&turned[..DATA + 104], &model[..DATA + 104]);
    assert_eq!(turned.len(), model.len());

    // A packed orientation reads back within the packing's steps.
    for q in [
        [0.0f32, 0.0, half, -half],
        [0.6, 0.0, 0.0, -0.8],
        [0.0, 0.0, half, half],
    ] {
        let back = fmt_odyssey::mdl::unpack_quaternion(fmt_odyssey::mdl::pack_quaternion(q));
        let dot: f32 = (0..4).map(|i| q[i] * back[i]).sum();
        assert!(dot.abs() > 0.999, "{q:?} read back as {back:?}");
    }

    // The map's file keeps a room's yaw, and leaves it out at 0.
    let are = fmt_odyssey::gff::Gff {
        file_type: *b"ARE ",
        root: level_edit::git::empty().root,
    };
    let mut map = NewMap::new("Turned", "danm14aa", "kjetest", are.clone());
    map.rooms.push(Room {
        yaw: 37.5,
        ..room.clone()
    });
    map.rooms.push(Room {
        yaw: 0.0,
        ..room.clone()
    });
    let text = map.write();
    assert_eq!(text.matches("yaw = ").count(), 1, "{text}");
    let read = NewMap::parse(&text, are).unwrap();
    assert_eq!(read.rooms, map.rooms);

    // A room's mark for keeping the weather out is the room's own. Of three
    // rooms the second is marked. With the first deleted, the mark is on
    // the same room, now the first. It used to be kept by the room's
    // number, and went to the room that took that number.
    let mut dry = read.clone();
    dry.rooms = ["a", "b", "c"]
        .map(|model| Room {
            model: model.into(),
            yaw: 0.0,
            ..room.clone()
        })
        .to_vec();
    dry.set_dry_room("kjetest", "KJETEST_02", true).unwrap();
    assert!(dry.set_dry_room("kjetest", "kjetest_04", true).is_err());
    let named = |rooms: Vec<(String, bool)>| -> Vec<(String, bool)> { rooms };
    assert_eq!(
        named(dry.dry_rooms("kjetest")),
        [
            ("kjetest_01".to_string(), false),
            ("kjetest_02".to_string(), true),
            ("kjetest_03".to_string(), false)
        ]
    );
    dry.rooms.remove(0);
    assert_eq!(
        (dry.rooms.iter())
            .map(|room| (room.model.as_str(), room.dry))
            .collect::<Vec<_>>(),
        [("b", true), ("c", false)]
    );
    // Written, the map's file says it of the one room, and the ARE made
    // for the map has the mark on that room. Both read back.
    let text = dry.write();
    assert_eq!(text.matches("dry = true").count(), 1, "{text}");
    let mut made = dry.clone();
    made.rooms_into_are("kjetest");
    assert_eq!(
        level_edit::settings::dry_rooms(&made.are),
        [
            ("kjetest_01".to_string(), true),
            ("kjetest_02".to_string(), false)
        ]
    );
    assert_eq!(
        NewMap::parse(&text, made.are.clone()).unwrap().rooms,
        dry.rooms
    );
    // A file written before the rooms kept the mark says nothing of it: the
    // marks are then read from the map's ARE, a room after the other.
    let older = text.replace("dry = true\n", "");
    assert_eq!(NewMap::parse(&older, made.are).unwrap().rooms, dry.rooms);
}

/// A project's links between floors (`docs/LEVEL-EDIT.md`, "Links between
/// floors"; `docs/NAV.md`): the navigation mesh takes a link only between
/// floors it does not join, finds the first link of a way between islands
/// (a jump either way, a drop down only, and for a walker that cannot jump
/// a drop alone), routes on foot as it did, and
/// writes a mesh without links as before; a jump or a drop is checked as
/// the containment audit moves a player; a project's area file keeps its
/// links. No installs.
#[test]
fn level_edit_nav_links() {
    use collision::jumps::{PLAIN_JUMP, link_lands};
    use collision::nav::{LinkKind, NavMesh};
    use collision::{BoxWorld, Solid};
    use level_edit::area::{KjkArea, NavLink};

    // Two floors that do not meet: the ground, and a platform's top a metre
    // up beside it.
    let square = |(x0, x1): (f32, f32), (y0, y1): (f32, f32), z: f32| {
        vec![
            [[x0, y0, z], [x1, y0, z], [x1, y1, z]],
            [[x0, y0, z], [x1, y1, z], [x0, y1, z]],
        ]
    };
    let mut floor = square((-5.0, 5.0), (-5.0, 5.0), 0.0);
    floor.extend(square((6.0, 10.0), (-2.0, 2.0), 1.0));
    let plain = NavMesh::build(&floor, 0.4);
    assert_eq!(plain.islands, 2);
    let mut nav = plain.clone();
    let refused = nav.add_links(&[
        (LinkKind::Jump, [4.5, 0.0, 0.0], [7.0, 0.0, 1.0]),
        (LinkKind::Drop, [9.5, 0.0, 1.0], [30.0, 0.0, 0.0]),
        (LinkKind::Jump, [0.0, 0.0, 0.0], [2.0, 0.0, 0.0]),
    ]);
    assert_eq!(
        refused.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
        [1, 2],
        "an end over no floor, and ends on one floor, are left out"
    );
    assert_eq!(nav.links.len(), 1);
    let ground = nav.island_at([0.0, 0.0, 0.0], 0.5, 0.5).unwrap();
    let top = nav.island_at([8.0, 0.0, 1.0], 0.5, 0.5).unwrap();
    assert_eq!(
        nav.first_link(ground, top, true),
        Some(([4.5, 0.0, 0.0], [7.0, 0.0, 1.0]))
    );
    assert_eq!(
        nav.first_link(top, ground, true),
        Some(([7.0, 0.0, 1.0], [4.5, 0.0, 0.0])),
        "a jump goes back the other way"
    );
    assert_eq!(nav.first_link(ground, ground, true), None);
    for (from, to) in [(ground, top), (top, ground)] {
        assert_eq!(
            nav.first_link(from, to, false),
            None,
            "a walker that cannot jump takes no jump link either way"
        );
    }
    let mut dropping = plain.clone();
    dropping.add_links(&[(LinkKind::Drop, [7.0, 0.0, 1.0], [4.5, 0.0, 0.0])]);
    for jumps in [true, false] {
        assert_eq!(
            dropping.first_link(top, ground, jumps),
            Some(([7.0, 0.0, 1.0], [4.5, 0.0, 0.0])),
            "a drop is open to every walker"
        );
    }
    assert_eq!(
        dropping.first_link(ground, top, true),
        None,
        "a drop goes down only"
    );
    assert!(nav.link_between([7.0, 0.0, 1.0], [4.5, 0.0, 0.0]).is_some());
    assert!(
        dropping
            .link_between([4.5, 0.0, 0.0], [7.0, 0.0, 1.0])
            .is_none()
    );
    // On foot, every route is as it was.
    let (a, b) = ([-4.0, -4.0, 0.0], [4.0, 3.0, 0.0]);
    assert_eq!(
        nav.route(a, b, false, &|_| true),
        plain.route(a, b, false, &|_| true)
    );
    assert!(nav.route(a, [8.0, 0.0, 1.0], false, &|_| true).is_none());
    // Written and read back; a mesh without links writes as before, and
    // its links follow.
    assert_eq!(NavMesh::decode(&nav.encode()).unwrap(), nav);
    assert_eq!(NavMesh::decode(&plain.encode()).unwrap(), plain);
    assert!(nav.encode().starts_with(&plain.encode()));
    assert_ne!(nav.digest(), plain.digest());

    // The jump and the drop checked on boxes: the ground, and the platform
    // a metre high.
    let world =
        BoxWorld::floor(20.0, 0.0, 1.0).with(Solid::level([6.0, -2.0, 0.0], [10.0, 2.0, 1.0]));
    assert_eq!(
        link_lands(
            &world,
            ([4.5, 0.0, 0.0], [7.0, 0.0, 1.0]),
            PLAIN_JUMP,
            false
        ),
        Ok(())
    );
    assert_eq!(
        link_lands(
            &world,
            ([9.5, 0.0, 1.0], [12.0, 0.0, 0.0]),
            PLAIN_JUMP,
            true
        ),
        Ok(())
    );
    let refused = |world: &BoxWorld, ends, drop| {
        link_lands(world, ends, PLAIN_JUMP, drop).expect_err("refused")
    };
    let tall =
        BoxWorld::floor(20.0, 0.0, 1.0).with(Solid::level([6.0, -2.0, 0.0], [10.0, 2.0, 2.5]));
    assert!(refused(&tall, ([4.5, 0.0, 0.0], [7.0, 0.0, 2.5]), false).contains("higher"));
    let walled = world
        .clone()
        .with(Solid::level([5.5, -3.0, 0.0], [5.7, 3.0, 3.0]));
    assert!(
        refused(&walled, ([4.5, 0.0, 0.0], [7.0, 0.0, 1.0]), false).contains("blocked by obstacle")
    );
    assert!(refused(&world, ([4.5, 0.0, 0.0], [7.0, 0.0, 1.0]), true).contains("must go down"));
    assert!(
        refused(&world, ([9.5, 0.0, 1.0], [25.0, 0.0, 0.0]), true).contains("No solid surface")
    );
    assert!(
        refused(&world, ([-4.0, 0.0, 0.0], [4.0, 0.0, 0.0]), false).contains("max jump distance")
    );

    // A project's area file keeps its links.
    let mut area = KjkArea::default();
    area.links.push(NavLink {
        kind: LinkKind::Jump,
        from: [4.5, 0.0, 0.0],
        to: [7.0, 0.0, 1.0],
    });
    area.links.push(NavLink {
        kind: LinkKind::Drop,
        from: [9.5, 0.0, 1.0],
        to: [12.0, 0.0, 0.0],
    });
    let text = area.write();
    assert!(text.contains("kind = \"drop\""), "{text}");
    assert_eq!(KjkArea::parse(&text).unwrap(), area);

    // A link's take-off distance is never below the distance at which a
    // walker has reached a corner. A walker then never turns toward the
    // landing before it is close enough to jump.
    let take_off = |units: f32| {
        rules::RuleBook::defaults().apply_toml(&format!("walking.route.take_off = {units:.1}"))
    };
    assert!(take_off(sim::walk::REACHED - 1.0).is_err());
    assert!(take_off(sim::walk::REACHED).is_ok());
}

/// A script's move over a project's links between floors
/// (`docs/LEVEL-EDIT.md`, "Links between floors"). A creature that KOTOR's
/// walker moves at a walk is sent to a goal on another floor. It jumps onto
/// a ledge 0.6 m high by a jump link. It walks off the ledge by a drop link
/// and falls, and is never set down on the floor below in one step. It jumps
/// a gap 2 m wide by a jump link, which it clears only because it runs up to
/// the jump instead of jumping at its walk. With no link, it stays on its
/// own floor. Two runs of the same jump end in the same snapshot. No
/// installs.
#[test]
fn script_move_crosses_links() {
    use collision::nav::{LinkKind, NavMesh};
    use sim::module::{Body, ObjectKind, Placement};

    const STEP_MS: u32 = 8;
    const RUN_MS: u32 = 10_000;
    const LEDGE: f32 = 0.6;
    // The near floor runs from x = -8 m to 0 at height 0. The far floor runs
    // from `far.0` to `far.1` at height `rise`. A pit 3 m deep lies under
    // any gap between them. The creature walks from `start` to `goal` (its
    // feet, metres). It returns the last snapshot, the creature's feet, and
    // the most its feet went down in one step (metres).
    let run = |(far, rise): ((f32, f32), f32),
               link: Option<(LinkKind, [f32; 3], [f32; 3])>,
               (start, goal): ([f32; 3], [f32; 3])| {
        let solid = collision::Tag::level(collision::Contents::SOLID, 1);
        let mut builder = collision::LevelBuilder::new();
        builder.aabb([-8.0, -3.0, -1.0], [0.0, 3.0, 0.0], solid);
        builder.aabb([far.0, -3.0, -1.0], [far.1, 3.0, rise], solid);
        builder.aabb([-8.0, -3.0, -4.0], [far.1, 3.0, -3.0], solid);
        let square = |(x0, x1): (f32, f32), z: f32| {
            [
                [[x0, -3.0, z], [x1, -3.0, z], [x1, 3.0, z]],
                [[x0, -3.0, z], [x1, 3.0, z], [x0, 3.0, z]],
            ]
        };
        let tops: Vec<[[f32; 3]; 3]> = square((-8.0, 0.0), 0.0)
            .into_iter()
            .chain(square(far, rise))
            .collect();
        let mut nav = NavMesh::build(&tops, sim::walk::CLEARANCE * collision::UNIT);
        if let Some(link) = link {
            assert!(
                nav.add_links(&[link]).is_empty(),
                "the link joins the floors"
            );
        }
        let ground = sim::determinism::proving_ground();
        let mut module = (**ground.module().expect("the proving ground's module")).clone();
        module.entry.position = [-7.0, 2.5, 0.0];
        let Placement::Own(mut creature) = module.placements[0].clone() else {
            panic!("the proving ground's first placement is its own");
        };
        creature.kind = ObjectKind::Creature;
        creature.tag = "walker".into();
        creature.opens = sim::module::Opens::Never;
        creature.position = start;
        creature.sheet = Some(sim::combat::Sheet {
            faction: sim::combat::sheet::factions::PLAYER,
            ..sim::combat::Sheet::dev_soldier()
        });
        creature.body = Some(Body {
            appearance: 0,
            size: 3,
            movement: 4,
            walk_mps: 1.75,
            run_mps: 4.0,
            head_arc_h: 0.0,
            bag: 0,
            destroy_ms: 0,
            fade_ms: None,
            bulk: None,
        });
        module.placements = vec![Placement::Own(creature)];
        let level = sim::Level::new(
            "links",
            std::sync::Arc::new(builder.build()),
            std::sync::Arc::new(sim::motion::AnimTable::stand_in()),
        )
        .with_module(module)
        .with_nav(nav);
        let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), level).expect("a world");
        let mut last = world.snapshot();
        let walker = (last.entities.iter())
            .find(|entity| matches!(entity.kind, sim::Kind::Object(ObjectKind::Creature, _)))
            .expect("the creature")
            .id
            .0;
        let unit = collision::UNIT;
        let point = [
            goal[0] / unit,
            goal[1] / unit,
            goal[2] / unit - sim::motion::SOLE_Z,
        ];
        let origin = |snapshot: &sim::Snapshot| {
            (snapshot.entities.iter())
                .find(|entity| entity.id.0 == walker)
                .and_then(|entity| entity.player)
                .expect("the creature's body")
                .origin
        };
        let mut steepest: f32 = 0.0;
        for _ in 0..RUN_MS / STEP_MS {
            let mut state = world.script_state().clone();
            state.goals.insert(
                walker,
                sim::script::actions::Goal {
                    point,
                    range: sim::walk::REACHED,
                    run: false,
                },
            );
            world.set_script_state(state);
            let before = origin(&last)[2];
            last = sim::step(
                &mut world,
                last.tick + 1,
                &sim::TickInput::default(),
                STEP_MS,
                sim::StepReason::Authority,
            );
            steepest = steepest.max((before - origin(&last)[2]) * unit);
        }
        let at = origin(&last);
        let feet = [
            at[0] * unit,
            at[1] * unit,
            (at[2] + sim::motion::SOLE_Z) * unit,
        ];
        (last, feet, steepest)
    };
    let near = |feet: [f32; 3], goal: [f32; 3]| {
        (feet[0] - goal[0]).hypot(feet[1] - goal[1]) < 0.5 && (feet[2] - goal[2]).abs() < 0.1
    };

    let ledge = ((0.0, 4.0), LEDGE);
    let up = (LinkKind::Jump, [-0.6, 0.0, 0.0], [1.0, 0.0, LEDGE]);
    let to_ledge = ([-6.0, 0.0, 0.0], [2.5, 0.0, LEDGE]);
    let (jumped, feet, _) = run(ledge, Some(up), to_ledge);
    assert!(
        near(feet, to_ledge.1),
        "a jump link onto the ledge: {feet:?}"
    );
    let (again, ..) = run(ledge, Some(up), to_ledge);
    assert!(
        jumped == again,
        "two runs of the jump end in the same snapshot"
    );

    let down = (LinkKind::Drop, [1.0, 0.0, LEDGE], [-0.6, 0.0, 0.0]);
    let off_ledge = ([2.5, 0.0, LEDGE], [-4.0, 0.0, 0.0]);
    let (_, feet, steepest) = run(ledge, Some(down), off_ledge);
    assert!(
        near(feet, off_ledge.1),
        "a drop link off the ledge: {feet:?}"
    );
    assert!(
        steepest < 0.1,
        "the creature falls off the ledge: {steepest} m in one step"
    );

    let (_, feet, _) = run(ledge, None, to_ledge);
    assert!(
        feet[0] < 0.0 && feet[2].abs() < 0.1,
        "with no link the creature stays on its floor: {feet:?}"
    );

    let gap = ((2.0, 6.0), 0.0);
    let across = (LinkKind::Jump, [-0.4, 0.0, 0.0], [2.4, 0.0, 0.0]);
    let over_gap = ([-6.0, 0.0, 0.0], [4.5, 0.0, 0.0]);
    let (_, feet, _) = run(gap, Some(across), over_gap);
    assert!(
        near(feet, over_gap.1),
        "a jump link over a gap 2 m wide: {feet:?}"
    );
}

/// Many objects at once (`docs/LEVEL-EDIT.md`, "Many objects at once"):
/// three objects and a prop selected, moved, turned round their middle,
/// copied and deleted together, each as one undo step; and objects copied
/// out of one project, with the template of its own they use, and pasted
/// into another, where a template of that name holding something else is
/// pasted under a new name.
///
/// Pasted text whose template is named with a separator, a letter outside
/// ASCII, 17 characters or nothing is refused, for the template's own name
/// and for the name it was copied from. A template copied from none is
/// read. A copy's new name is cut to 16 bytes before a whole character,
/// where a cut inside a letter of two bytes stopped the program.
///
/// Three edits of one setting, each less than a second after the one
/// before, are one undo step, as a slider dragged makes them. An edit
/// starts a new step after an undo, after a second, for another setting,
/// after another edit, and after a refused edit. No installs.
#[test]
fn level_edit_selection() {
    use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue};
    use level_edit::area::Prop;
    use level_edit::clip::Clip;
    use level_edit::template::Template;
    use level_edit::{Edit, Editor, Kind, Project, Target, git};

    let folder = std::env::temp_dir().join(format!("kjk-selection-{}", std::process::id()));
    let mut editor = Editor::new(Project::new(&folder, "k1", "danm13", "m13aa", git::empty()));
    for (kind, template, at) in [
        (Kind::Placeable, "plc_chair1", [0.0, 0.0, 0.0]),
        (Kind::Placeable, "plc_chair2", [2.0, 0.0, 0.0]),
        (Kind::Creature, "n_guard", [0.0, 2.0, 0.0]),
    ] {
        editor
            .apply(Edit::AddObject {
                kind,
                template: template.into(),
                position: at,
                facing: 0.0,
                base: None,
            })
            .unwrap();
    }
    editor
        .apply(Edit::AddProp(Prop {
            name: "crate".into(),
            model: "models/map_objects/crate.md3".into(),
            position: [2.0, 2.0, 0.0],
            yaw: 0.0,
            scale: 1.0,
            solid: false,
            kind: level_edit::PropKind::JediAcademy,
        }))
        .unwrap();
    let (chair, other, guard, prop) = (
        Target::Object(Kind::Placeable, 0),
        Target::Object(Kind::Placeable, 1),
        Target::Object(Kind::Creature, 0),
        Target::Prop(0),
    );
    // Selected one by one with Ctrl: the last clicked shows its details.
    editor.select(Some(chair), false);
    editor.select(Some(other), true);
    editor.select(Some(guard), true);
    editor.select(Some(prop), true);
    assert_eq!(editor.selected, Some(prop));
    assert_eq!(editor.selection().len(), 4);
    editor.select(Some(prop), true);
    assert_eq!(
        editor.selection(),
        [guard, other, chair],
        "Ctrl on a selected one takes it out"
    );
    editor.select(Some(prop), true);
    assert_eq!(editor.selection_centre(), Some([1.0, 1.0, 0.0]));
    // A selection set another way stands alone.
    editor.selected = Some(chair);
    assert_eq!(editor.selection(), [chair]);
    editor.select_all(vec![prop, guard, other, chair]);

    // Moved together, one undo step.
    let depth = editor.undo_depth();
    editor.apply_many(editor.moves_by([1.0, 0.0, 0.5])).unwrap();
    assert_eq!(editor.undo_depth(), depth + 1);
    assert_eq!(editor.placement(chair).unwrap().0, [1.0, 0.0, 0.5]);
    assert_eq!(editor.placement(prop).unwrap().0, [3.0, 2.0, 0.5]);
    assert_eq!(
        editor.selection(),
        [prop, guard, other, chair],
        "the selection stays"
    );
    assert!(editor.undo());
    assert_eq!(editor.placement(chair).unwrap().0, [0.0, 0.0, 0.0]);
    assert_eq!(editor.placement(prop).unwrap().0, [2.0, 2.0, 0.0]);
    assert_eq!(
        editor.selection().len(),
        4,
        "undo brings the selection back"
    );

    // Turned a quarter round their middle: each moves round it and turns.
    let centre = editor.selection_centre().unwrap();
    editor
        .apply_many(editor.turns_round(centre, 90.0, (1.0, 0.0)))
        .unwrap();
    let (at, facing) = editor.placement(chair).unwrap();
    assert!((at[0] - 2.0).abs() < 1e-5 && at[1].abs() < 1e-5, "{at:?}");
    assert!((facing - 90.0).abs() < 1e-4);
    let (at, _) = editor.placement(prop).unwrap();
    assert!(at[0].abs() < 1e-5 && (at[1] - 2.0).abs() < 1e-5, "{at:?}");
    assert!(editor.undo());

    // Copied together: the copies are selected.
    editor
        .apply_many(
            editor
                .selection()
                .into_iter()
                .map(Edit::Duplicate)
                .collect(),
        )
        .unwrap();
    assert_eq!(editor.selection().len(), 4);
    assert!(!editor.selection().contains(&chair));
    assert_eq!(editor.entries().len(), 6);
    assert_eq!(editor.project.kjk.props.len(), 2);
    assert!(editor.undo());
    assert_eq!(editor.entries().len(), 3);

    // Deleted together, the lists from their ends, one undo step.
    editor.select_all(vec![chair, other, prop]);
    editor.apply_many(editor.deletes()).unwrap();
    assert_eq!(editor.entries().len(), 1);
    assert!(editor.project.kjk.props.is_empty());
    assert!(editor.selection().is_empty());
    assert!(editor.undo());
    assert_eq!(editor.entries().len(), 3);
    assert!(
        editor.apply_many(Vec::new()).is_err(),
        "nothing to do is refused"
    );

    // A copy of the chair with a template of the project's own, and the
    // prop, pasted into another project of the same game.
    let template = |marker: u8| Template {
        restype: fmt_odyssey::ResType::UTP,
        from: "plc_chair1".into(),
        gff: Gff {
            file_type: *b"UTP ",
            root: GffStruct {
                id: u32::MAX,
                fields: vec![GffField {
                    label: b"Useable".to_vec(),
                    value: GffValue::Byte(marker),
                }],
            },
        },
    };
    editor
        .project
        .templates
        .insert("kje1_plc_chair1".into(), template(1));
    git::set_template(
        &mut editor.project.git,
        Kind::Placeable,
        0,
        "kje1_plc_chair1",
    );
    let clip = Clip::of(&editor.project, &[chair, prop], [1.0, 1.0, 0.0]);
    assert_eq!(clip.entries.len(), 1);
    assert_eq!(clip.templates.len(), 1);
    let text = clip.write();
    assert!(text.starts_with(level_edit::clip::HEAD));
    assert_eq!(
        Clip::read(&text).unwrap(),
        clip,
        "a copy reads back as written"
    );
    // Pasted text may be anyone's. A copied template's own name and the
    // name it was copied from are a game resource's names: 1 to 16
    // letters, digits, `_`, `-` and `+`. A template that was copied from
    // none has no such name, and is read.
    let named = |key: &str, with: &str| {
        let (name, made) = &clip.templates[0];
        let had = match key {
            "name" => format!("name = \"{name}\""),
            _ => format!("from = \"{}\"", made.from),
        };
        assert_eq!(text.matches(&had).count(), 1, "{had} in {text}");
        text.replace(&had, &format!("{key} = {with}"))
    };
    for wrong in [
        "'..\\..\\x'",
        "\"a/b\"",
        "\"seventeen_letters\"",
        "\"plc_ch\u{e4}ir\"",
        "\"\"",
    ] {
        assert!(Clip::read(&named("name", wrong)).is_err(), "name {wrong}");
    }
    for wrong in ["'..\\..\\x'", "\"plc_ch\u{e4}ir\"", "\"seventeen_letters\""] {
        assert!(Clip::read(&named("from", wrong)).is_err(), "from {wrong}");
    }
    assert!(Clip::read(&named("from", "\"\"")).is_ok());
    assert!(Clip::read(&named("from", "\"k_hmis_talk0+\"")).is_ok());
    assert!(Clip::read(&named("from", "\"k_pkor_!knexcav\"")).is_ok());
    // A copy's new name is `kjeN_` and the name it was copied from, cut to
    // 16 bytes before a whole character. Cut inside a letter of two bytes,
    // the name stopped the program.
    use level_edit::template::{fresh_name, series_name};
    assert_eq!(series_name(12, "plc_footlocker01"), "kje12_plc_footlo");
    assert_eq!(
        series_name(1, "\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}"),
        "kje1_\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}"
    );
    assert_eq!(
        fresh_name("\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}", |_| false),
        "kje1_\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}"
    );

    let mut other_project = Editor::new(Project::new(
        &folder.join("other"),
        "k1",
        "danm14aa",
        "m14aa",
        git::empty(),
    ));
    // Its own template of that name holds something else.
    other_project
        .project
        .templates
        .insert("kje1_plc_chair1".into(), template(0));
    other_project
        .apply(Edit::Paste {
            clip: Box::new(Clip::read(&text).unwrap()),
            at: [10.0, 10.0, 1.0],
            taken: vec!["kje2_plc_chair1".into()],
        })
        .unwrap();
    let pasted = other_project.entries();
    assert_eq!(pasted.len(), 1);
    assert_eq!(
        pasted[0].position,
        [9.0, 9.0, 1.0],
        "the copy's middle lands where asked"
    );
    assert_eq!(
        pasted[0].template, "kje3_plc_chair1",
        "a template of the same name holding something else is pasted under a name the install does not take"
    );
    assert_eq!(
        other_project.project.templates["kje3_plc_chair1"],
        template(1)
    );

    assert_eq!(
        other_project.project.templates["kje1_plc_chair1"],
        template(0)
    );
    assert_eq!(
        other_project.project.kjk.props[0].position,
        [11.0, 11.0, 1.0]
    );
    assert_eq!(
        other_project.selection().len(),
        2,
        "what was pasted is selected"
    );
    assert!(other_project.undo());
    assert!(other_project.entries().is_empty());
    // An ambient effect copied alone. The copy is not empty, reads back
    // from its text as written, and is pasted where asked. It used to
    // count as a copy that holds nothing, which a paste refuses.
    let fire = level_edit::effects::AmbientEffect::new("fire", "effects/env/fire.efx", [3.0; 3]);
    editor.apply(Edit::AddEffect(fire.clone())).unwrap();
    let alone = Clip::of(&editor.project, &[Target::Effect(0)], [3.0; 3]);
    assert_eq!(alone.kjk.effects, std::slice::from_ref(&fire));
    assert!(!alone.is_empty());
    assert!(Clip::of(&editor.project, &[Target::Entry], [0.0; 3]).is_empty());
    let alone = Clip::read(&alone.write()).unwrap();
    other_project
        .apply(Edit::Paste {
            clip: Box::new(alone),
            at: [5.0, 6.0, 7.0],
            taken: Vec::new(),
        })
        .unwrap();
    assert_eq!(
        other_project.project.kjk.effects,
        [level_edit::effects::AmbientEffect {
            at: [5.0, 6.0, 7.0],
            ..fire
        }]
    );
    // Pasted again into the same project, the same template is used.
    editor
        .apply(Edit::Paste {
            clip: Box::new(clip.clone()),
            at: [1.0, 1.0, 0.0],
            taken: Vec::new(),
        })
        .unwrap();
    assert_eq!(editor.entries()[3].template, "kje1_plc_chair1");
    // A copy of the other game's is refused.
    let mut tsl = clip.clone();
    tsl.game = "tsl".into();
    assert!(
        editor
            .apply(Edit::Paste {
                clip: Box::new(tsl),
                at: [0.0; 3],
                taken: Vec::new(),
            })
            .is_err()
    );

    // A run of edits to one setting, as a slider dragged makes them, is
    // one undo step. Each was a step of its own.
    let ms = std::time::Duration::from_millis;
    let mut runs = Editor::new(Project::new(&folder, "k1", "danm13", "m13aa", git::empty()));
    for x in [0.0, 5.0] {
        runs.apply(Edit::AddObject {
            kind: Kind::Placeable,
            template: "plc_chair1".into(),
            position: [x, 0.0, 0.0],
            facing: 0.0,
            base: None,
        })
        .unwrap();
    }
    let chair = Target::Object(Kind::Placeable, 0);
    let to = |x: f32| Edit::Move(chair, [x, 0.0, 0.0]);
    let depth = runs.undo_depth();
    runs.apply_run("x", ms(0), to(1.0)).unwrap();
    runs.apply_run("x", ms(300), to(2.0)).unwrap();
    runs.apply_run("x", ms(1200), to(3.0)).unwrap();
    assert_eq!(runs.undo_depth(), depth + 1);
    assert!(runs.undo());
    assert_eq!(runs.entries()[0].position, [0.0, 0.0, 0.0]);
    assert!(runs.redo());
    assert_eq!(runs.entries()[0].position, [3.0, 0.0, 0.0]);
    // An undo and a redo changed the project, so the run does not go on.
    runs.apply_run("x", ms(1300), to(4.0)).unwrap();
    assert_eq!(runs.undo_depth(), depth + 2);
    // A second after the edit before it, an edit starts a new step.
    runs.apply_run("x", ms(2300), to(5.0)).unwrap();
    assert_eq!(runs.undo_depth(), depth + 3);
    // So does an edit of another setting.
    runs.apply_run("y", ms(2400), to(6.0)).unwrap();
    assert_eq!(runs.undo_depth(), depth + 4);
    // So does an edit after something else was edited in between.
    let other = Target::Object(Kind::Placeable, 1);
    runs.apply(Edit::Move(other, [9.0, 0.0, 0.0])).unwrap();
    runs.apply_run("y", ms(2500), to(7.0)).unwrap();
    assert_eq!(runs.undo_depth(), depth + 6);
    // A refused edit changes nothing, and the edit after it joins nothing.
    assert!(runs.apply_run("y", ms(2600), to(f32::NAN)).is_err());
    assert_eq!(runs.undo_depth(), depth + 6);
    runs.apply_run("y", ms(2700), to(8.0)).unwrap();
    assert_eq!(runs.undo_depth(), depth + 7);
    assert!(runs.undo());
    assert_eq!(runs.entries()[0].position, [7.0, 0.0, 0.0]);
}

/// The area's sun set by a level editor project (`docs/LEVEL-EDIT.md`,
/// "The sun"): seen from the level's middle by its bearing, height and
/// distance, turned and raised there, kept by the area file, set and given
/// back with undo, and turned with Rotate round the level's middle.
///
/// The sun selected with two boxes: the selection's middle is the boxes'
/// middle, a move of the selection moves the boxes and leaves the sun, and a
/// turn of the selection turns the sun as many degrees round the level's
/// middle.
///
/// A light the game places at a fitting, selected with the boxes and the
/// sun, does not count in the selection's middle. Alone, its place is the
/// middle. A copy of the selection copies the boxes and passes over the
/// sun, the fitted light and a map's entry. No installs.
#[test]
fn level_edit_sun() {
    use level_edit::area::{KjkArea, SunLight};
    use level_edit::{Edit, Editor, Project, Target, git};

    let middle = [10.0, 20.0, 0.0];
    let sun = SunLight {
        at: [10.0, 120.0, 100.0],
        colour: [1.0, 0.9, 0.8],
        multiplier: 1.0,
        radius: 2000.0,
    };
    let (bearing, height, distance) = sun.seen_from(middle);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    assert!(
        near(bearing, 90.0) && near(height, 45.0),
        "{bearing} {height}"
    );
    assert!(near(distance, 100.0 * 2f32.sqrt()));
    let turned = sun.placed(
        middle,
        (180.0, 30.0, distance),
        &collision::trig::sin_cos_deg,
    );
    let (b, h, d) = turned.seen_from(middle);
    assert!(
        near(b.abs(), 180.0) && near(h, 30.0) && near(d, distance),
        "{b} {h} {d}"
    );
    assert_eq!((turned.colour, turned.radius), (sun.colour, sun.radius));

    // The area file keeps it, and an area without one writes none.
    let area = KjkArea {
        sun: Some(sun),
        ..KjkArea::default()
    };
    assert_eq!(KjkArea::parse(&area.write()).unwrap(), area);
    assert!(!KjkArea::default().write().contains("[sun]"));

    let folder = std::env::temp_dir().join(format!("kjk-sun-{}", std::process::id()));
    let mut editor = Editor::new(Project::new(
        &folder,
        "k1",
        "danm14aa",
        "m14aa",
        git::empty(),
    ));
    // No sun of the game's or the project's: none to turn.
    assert_eq!(editor.sun(), None);
    assert!(editor.apply(Edit::Turn(Target::Sun, 90.0)).is_err());
    editor.game_sun = Some(sun);
    editor.level_middle = middle;
    assert_eq!(editor.placement(Target::Sun), Some((middle, bearing)));
    // Turned with Rotate: it becomes the project's, its height kept.
    editor.apply(Edit::Turn(Target::Sun, 0.0)).unwrap();
    let own = editor.project.kjk.sun.expect("the project's sun");
    let (b, h, _) = own.seen_from(middle);
    assert!(near(b, 0.0) && near(h, 45.0), "{b} {h}");
    assert!(
        editor.apply(Edit::Move(Target::Sun, [0.0; 3])).is_err(),
        "the sun is turned, not moved"
    );
    assert!(editor.apply(Edit::Duplicate(Target::Sun)).is_err());
    assert!(editor.apply(Edit::Delete(Target::Sun)).is_err());
    // Too short a reach is refused; the game's sun comes back.
    assert!(
        editor
            .apply(Edit::SetSun(Some(SunLight {
                radius: 50.0,
                ..own
            })))
            .is_err()
    );
    editor.apply(Edit::SetSun(None)).unwrap();
    assert_eq!(editor.sun(), Some(sun));
    assert!(editor.undo());
    assert_eq!(editor.project.kjk.sun, Some(own));
    assert!(editor.undo());
    assert_eq!(editor.project.kjk.sun, None);

    // The sun selected with two boxes. The selection's middle is the
    // boxes' middle: the sun, which has no place of its own, does not
    // count in it. Alone, it stands for the level's middle.
    let ledge = |name: &str, centre: [f32; 3]| {
        Edit::AddBox(level_edit::CollisionBox {
            name: name.into(),
            centre,
            size: [1.0; 3],
            yaw: 0.0,
            role: level_edit::BoxRole::Solid,
        })
    };
    editor.apply(ledge("a", [0.0; 3])).unwrap();
    editor.apply(ledge("b", [2.0, 0.0, 0.0])).unwrap();
    editor.select_all(vec![Target::Sun]);
    assert_eq!(editor.selection_centre(), Some(middle));
    let all = vec![Target::Box(0), Target::Sun, Target::Box(1)];
    editor.select_all(all.clone());
    assert_eq!(editor.selection_centre(), Some([1.0, 0.0, 0.0]));
    // Moved, the boxes go and the sun stays. A move was made for the sun
    // too, which is refused, and nothing selected moved.
    editor.apply_many(editor.moves_by([0.0, 0.0, 3.0])).unwrap();
    let centres = |editor: &Editor| -> Vec<[f32; 3]> {
        (editor.project.kjk.boxes.iter())
            .map(|shape| shape.centre)
            .collect()
    };
    assert_eq!(centres(&editor), [[0.0, 0.0, 3.0], [2.0, 0.0, 3.0]]);
    assert_eq!(editor.sun(), Some(sun));
    assert_eq!(editor.selection(), all);
    // Turned a quarter round their middle, the boxes go round it and face
    // a quarter on. The sun goes a quarter round the level's middle, from
    // its bearing of 90 degrees to 180, its height kept.
    editor
        .apply_many(editor.turns_round([1.0, 0.0, 3.0], 90.0, (1.0, 0.0)))
        .unwrap();
    assert_eq!(centres(&editor), [[1.0, -1.0, 3.0], [1.0, 1.0, 3.0]]);
    assert!((editor.project.kjk.boxes.iter()).all(|shape| shape.yaw == 90.0));
    let (b, h, _) = editor.sun().unwrap().seen_from(middle);
    assert!(near(b.abs(), 180.0) && near(h, 45.0), "{b} {h}");

    // A light the game places at a fitting is not moved. Selected with
    // the boxes and the sun, it does not count in the selection's middle.
    // It counted, so the gizmo stood off the boxes, towards the light.
    // Selected alone, the light's own place is the middle.
    let fitted = level_edit::PlacedLight {
        at: [9.0, 9.0, 9.0],
        ..level_edit::PlacedLight::default()
    };
    editor.seen_lights = vec![(fitted, "a fitting".into())];
    let mixed = vec![
        Target::Box(0),
        Target::Sun,
        Target::Fitted(0),
        Target::Box(1),
    ];
    editor.select_all(mixed.clone());
    assert_eq!(editor.selection_centre(), Some([1.0, 0.0, 3.0]));
    editor.select_all(vec![Target::Fitted(0)]);
    assert_eq!(editor.selection_centre(), Some([9.0, 9.0, 9.0]));
    // Copied together, the boxes are copied, and the sun, the fitted light
    // and a map's entry are passed over. A copy was asked of each, the
    // sun's was refused, and nothing was copied.
    editor.select_all(mixed);
    assert_eq!(editor.duplicates().len(), 2);
    editor.apply_many(editor.duplicates()).unwrap();
    assert_eq!(editor.project.kjk.boxes.len(), 4);
    assert_eq!(editor.selection(), [Target::Box(2), Target::Box(3)]);
    editor.select_all(vec![Target::Entry, Target::Sun, Target::Fitted(0)]);
    assert!(editor.duplicates().is_empty());
}

/// The level editor's data (`level_edit`, proposed 2026-11-19, awaiting
/// approval): a GIT made here with one creature, one placeable and one
/// waypoint. The editor moves, turns, copies and deletes them, adds a
/// placeable from a template, a Jedi Academy prop and a collision box, then
/// undoes and redoes. The project is saved into a temporary folder and read
/// back: the GIT's objects, the props and the boxes come back as they were
/// written, and the file reads back to the same bytes. A door cannot be
/// moved, a box cannot be made thinner than 2 cm, and a tag longer than 32
/// characters stops the save with nothing written. A run without a project
/// adds nothing to any module's collision. No installs.
#[test]
fn level_edit_round_trip() {
    use level_edit::{CollisionBox, Edit, Editor, Kind, Project, Prop, Target, git};

    let mut start = git::empty();
    git::add(
        &mut start,
        Kind::Creature,
        "n_commoner",
        [1.0, 2.0, 0.0],
        90.0,
    );
    git::add(
        &mut start,
        Kind::Placeable,
        "plc_footlker",
        [3.0, 4.0, 0.0],
        0.0,
    );
    git::add(
        &mut start,
        Kind::Waypoint,
        "wp_start",
        [5.0, 6.0, 0.0],
        180.0,
    );
    git::add(&mut start, Kind::Door, "door_hawk", [7.0, 8.0, 0.0], 0.0);
    let folder = std::env::temp_dir().join(format!("kjk-level-edit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut editor = Editor::new(Project::new(&folder, "k1", "ebo_m12aa", "m12aa", start));
    let count = |editor: &Editor, kind: Kind| {
        editor
            .entries()
            .iter()
            .filter(|entry| entry.kind == kind)
            .count()
    };
    assert_eq!(editor.entries().len(), 4);

    let creature = Target::Object(Kind::Creature, 0);
    editor
        .apply(Edit::Move(creature, [1.5, 2.5, 0.25]))
        .unwrap();
    editor.apply(Edit::Turn(creature, 45.0)).unwrap();
    let (at, facing) = editor.placement(creature).unwrap();
    assert_eq!(at, [1.5, 2.5, 0.25]);
    assert!((facing - 45.0).abs() < 1e-3, "the creature faces {facing}");
    editor
        .apply(Edit::Duplicate(Target::Object(Kind::Placeable, 0)))
        .unwrap();
    assert_eq!(count(&editor, Kind::Placeable), 2);
    editor
        .apply(Edit::Delete(Target::Object(Kind::Waypoint, 0)))
        .unwrap();
    assert_eq!(count(&editor, Kind::Waypoint), 0);
    editor
        .apply(Edit::AddObject {
            kind: Kind::Placeable,
            template: "plc_chair1".into(),
            position: [9.0, 9.0, 0.0],
            facing: 30.0,
            base: None,
        })
        .unwrap();
    editor
        .apply(Edit::AddProp(Prop {
            name: String::new(),
            model: "models/map_objects/imperial/crate_h.md3".into(),
            position: [2.0, 2.0, 0.0],
            yaw: 10.0,
            scale: 1.5,
            solid: true,
            kind: level_edit::PropKind::JediAcademy,
        }))
        .unwrap();
    editor
        .apply(Edit::AddBox(CollisionBox {
            name: "ledge".into(),
            centre: [4.0, 4.0, 2.0],
            size: [2.0, 1.0, 0.3],
            yaw: 30.0,
            role: level_edit::BoxRole::Solid,
        }))
        .unwrap();
    // Doors move since the editor places them (2026-11-21); a light the
    // game places at a fitting is still refused.
    assert!(
        editor
            .apply(Edit::Move(Target::Fitted(0), [0.0; 3]))
            .is_err(),
        "a light the game places does not move"
    );
    assert!(
        editor.apply(Edit::Resize(0, [2.0, 1.0, 0.01])).is_err(),
        "a box 1 cm thick is refused"
    );

    // Undo the box, the prop and the added placeable; redo all three.
    let done = editor.project.clone();
    for _ in 0..3 {
        assert!(editor.undo());
    }
    assert_eq!(count(&editor, Kind::Placeable), 2);
    assert!(editor.project.kjk.props.is_empty() && editor.project.kjk.boxes.is_empty());
    for _ in 0..3 {
        assert!(editor.redo());
    }
    assert_eq!(editor.project, done);

    // Saved and read back.
    editor.save("approved test").unwrap();
    let read = Project::open(&folder).unwrap();
    assert_eq!(
        read.git, editor.project.git,
        "the GIT reads back as written"
    );
    assert_eq!(read.git.write(), editor.project.git.write());
    assert_eq!(
        read.kjk, editor.project.kjk,
        "the props and boxes read back"
    );
    assert_eq!(
        (read.game.as_str(), read.module.as_str(), read.area.as_str()),
        ("k1", "ebo_m12aa", "m12aa")
    );
    let entries = git::entries(&read.git);
    let added = entries
        .iter()
        .find(|entry| entry.template == "plc_chair1")
        .expect("the added placeable is in the GIT");
    assert_eq!(added.position, [9.0, 9.0, 0.0]);
    assert!((added.facing - 30.0).abs() < 1e-3);
    // A box's collision is one convex brush, with its corners where the
    // box is.
    let hull = read.kjk.boxes[0].hull();
    assert_eq!(
        (hull.points.len(), hull.faces.len(), hull.edges.len()),
        (8, 6, 12)
    );

    // A tag the games would cut stops the save, and nothing is written.
    let before = std::fs::read(folder.join("m12aa.git")).unwrap();
    let mut long = editor.project.clone();
    let tagged = git::add(&mut long.git, Kind::Placeable, "plc_chair1", [0.0; 3], 0.0);
    let list = long
        .git
        .root
        .fields
        .iter_mut()
        .find(|field| field.label == b"Placeable List")
        .unwrap();
    if let fmt_odyssey::gff::GffValue::List(items) = &mut list.value {
        items[tagged].fields.push(fmt_odyssey::gff::GffField {
            label: b"Tag".to_vec(),
            value: fmt_odyssey::gff::GffValue::String(vec![b'x'; 40]),
        });
    }
    assert!(
        long.save("approved test").is_err(),
        "a 40-character tag is refused"
    );
    assert_eq!(std::fs::read(folder.join("m12aa.git")).unwrap(), before);

    // An object's own template: a change copies the install's template
    // (made here, with no scripts and no inventory) into the project under
    // a new name, and points the object at it.
    let utp = fmt_odyssey::gff::Gff {
        file_type: *b"UTP ",
        root: fmt_odyssey::gff::GffStruct {
            id: u32::MAX,
            fields: vec![
                fmt_odyssey::gff::GffField {
                    label: b"TemplateResRef".to_vec(),
                    value: fmt_odyssey::gff::GffValue::ResRef(b"plc_chair1".to_vec()),
                },
                fmt_odyssey::gff::GffField {
                    label: b"OnUsed".to_vec(),
                    value: fmt_odyssey::gff::GffValue::ResRef(Vec::new()),
                },
                fmt_odyssey::gff::GffField {
                    label: b"Useable".to_vec(),
                    value: fmt_odyssey::gff::GffValue::Byte(0),
                },
                fmt_odyssey::gff::GffField {
                    label: b"HasInventory".to_vec(),
                    value: fmt_odyssey::gff::GffValue::Byte(0),
                },
            ],
        },
    };
    let bytes = utp.write();
    let read = |name: &str, _: fmt_odyssey::ResType| (name == "plc_chair1").then(|| bytes.clone());
    let taken = |name: &str| name == "kje1_plc_chair1";
    let chair = editor
        .entries()
        .into_iter()
        .find(|entry| entry.template == "plc_chair1")
        .expect("the added chair");
    let chair = Target::Object(Kind::Placeable, chair.index);
    let without = editor.project.clone();
    for change in [
        level_edit::Change::Flag("Useable".into(), true),
        level_edit::Change::Flag("HasInventory".into(), true),
        level_edit::Change::AddItem("g_i_credits001".into()),
        level_edit::Change::Script("OnUsed".into(), "k_my_script".into()),
    ] {
        editor
            .change_template(chair, &change, (&read, &taken))
            .unwrap();
    }
    // The first free name: the install has the first.
    let made = &editor.project.templates["kje2_plc_chair1"];
    assert_eq!(made.from, "plc_chair1");
    assert_eq!(
        level_edit::template::flag(&made.gff, "HasInventory"),
        Some(true)
    );
    assert_eq!(level_edit::template::items(&made.gff), ["g_i_credits001"]);
    assert_eq!(
        level_edit::template::scripts(&made.gff),
        [("OnUsed".to_string(), "k_my_script".to_string())]
    );
    let Target::Object(_, index) = chair else {
        unreachable!()
    };
    assert_eq!(
        editor.entry(Kind::Placeable, index).unwrap().template,
        "kje2_plc_chair1"
    );
    assert!(
        editor
            .change_template(
                Target::Object(Kind::Waypoint, 0),
                &level_edit::Change::Script("OnUsed".into(), String::new()),
                (&read, &taken)
            )
            .is_err(),
        "a waypoint has no template of its own"
    );
    editor.save("approved test").unwrap();
    assert!(folder.join("kje2_plc_chair1.utp").is_file());
    assert_eq!(
        Project::open(&folder).unwrap().templates,
        editor.project.templates,
        "the template reads back as written"
    );
    // Undone to before the copy: the object is the install's template's
    // again, and the save takes the copy out of the folder.
    for _ in 0..4 {
        assert!(editor.undo());
    }
    assert_eq!(editor.project, without);
    editor.save("approved test").unwrap();
    assert!(!folder.join("kje2_plc_chair1.utp").exists());

    // A new waypoint is read whole from its entry: it takes the template's
    // own fields, and its tag is changed in the entry, with no copy.
    let utw = fmt_odyssey::gff::GffStruct {
        id: u32::MAX,
        fields: vec![
            fmt_odyssey::gff::GffField {
                label: b"Tag".to_vec(),
                value: fmt_odyssey::gff::GffValue::String(b"SW_WAYPOINT001".to_vec()),
            },
            fmt_odyssey::gff::GffField {
                label: b"Comment".to_vec(),
                value: fmt_odyssey::gff::GffValue::String(b"the toolset's".to_vec()),
            },
        ],
    };
    editor
        .apply(Edit::AddObject {
            kind: Kind::Waypoint,
            template: "sw_waypoint001".into(),
            position: [3.0, 3.0, 0.0],
            facing: 90.0,
            base: Some(utw),
        })
        .unwrap();
    let waypoint = Target::Object(Kind::Waypoint, 0);
    editor
        .change_template(
            waypoint,
            &level_edit::Change::Tag("pebn_third".into()),
            (&read, &taken),
        )
        .unwrap();
    let entry = editor.entry(Kind::Waypoint, 0).unwrap();
    assert_eq!(
        (entry.tag.as_str(), entry.position),
        ("pebn_third", [3.0, 3.0, 0.0])
    );
    let item = git::item(&editor.project.git, Kind::Waypoint, 0).unwrap();
    assert!(
        item.get("Comment").is_none(),
        "the toolset's fields stay out"
    );
    assert!(
        editor.project.templates.is_empty(),
        "a waypoint gets no copy"
    );

    // A new trigger has a square outline round its position, and does not
    // turn.
    editor
        .apply(Edit::AddObject {
            kind: Kind::Trigger,
            template: "newgeneric001".into(),
            position: [5.0, 5.0, 0.0],
            facing: 0.0,
            base: None,
        })
        .unwrap();
    let trigger = editor
        .entries()
        .into_iter()
        .find(|entry| entry.kind == Kind::Trigger)
        .unwrap();
    let outline = git::outline(&editor.project.git, Kind::Trigger, trigger.index);
    assert_eq!(outline.len(), 4);
    assert!(
        outline
            .iter()
            .all(|p| p[0].abs() == 1.0 && p[1].abs() == 1.0)
    );
    assert!(
        editor
            .apply(Edit::Turn(
                Target::Object(Kind::Trigger, trigger.index),
                45.0
            ))
            .is_err()
    );
    let _ = std::fs::remove_dir_all(&folder);

    // No project is active in this process.
    assert!(level_edit::active::added("k1", "ebo_m12aa").is_none());
}

/// `level_edit::scripts`: a project's scripts compiled when it saves, in a
/// folder the test makes, against a catalog of its own.
#[test]
fn level_edit_project_scripts() {
    use level_edit::scripts::{compile_all, sources};

    let catalog = script_ncs::Catalog::parse(
        "int TRUE = 1;\n\
         // 0\n\
         object GetFirstPC();\n\
         // 1\n\
         void SendMessageToPC(object oPlayer, string szMessage);\n\
         // 2\n\
         string IntToString(int nInteger);\n",
    )
    .expect("the test's catalog reads");
    let folder = std::env::temp_dir().join(format!("kjk-project-scripts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let write = |name: &str, text: &str| std::fs::write(folder.join(name), text).unwrap();
    // The project's include, one of the install's, a script using both, one
    // with a mistake on its third line, and one whose name is too long.
    write("kje_inc.nss", "int KJE_Twice(int n) { return n * 2; }\n");
    write(
        "kje_hello.nss",
        "#include \"kje_inc\"\n#include \"game_inc\"\n\
         void main()\n{\n    SendMessageToPC(GetFirstPC(), IntToString(KJE_Twice(GAME_ANSWER)));\n}\n",
    );
    write("KJE_Broken.NSS", "void main()\n{\n    int n = 1\n}\n");
    write("kje_name_far_too_long.nss", "void main() {}\n");
    let install = |name: &str| (name == "game_inc").then(|| b"int GAME_ANSWER = 21;\n".to_vec());

    assert_eq!(
        sources(&folder)
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>(),
        [
            "kje_broken",
            "kje_hello",
            "kje_inc",
            "kje_name_far_too_long"
        ],
        "the scripts by lowercase name"
    );
    let compiled = compile_all(&folder, &install, &catalog);
    let outcome = |name: &str| {
        compiled
            .iter()
            .find(|each| each.name == name)
            .map(|each| each.outcome.clone())
    };
    assert_eq!(
        compiled.len(),
        3,
        "the include alone is not compiled: {compiled:?}"
    );
    let written = outcome("kje_hello").unwrap().expect("kje_hello compiles");
    assert_eq!(written, folder.join("kje_hello.ncs"));
    let ncs = fmt_odyssey::ncs::Ncs::parse(&std::fs::read(&written).unwrap()).unwrap();
    let calls: Vec<u16> = ncs
        .code
        .iter()
        .filter_map(|each| match each.op {
            fmt_odyssey::ncs::Op::Action { routine, .. } => Some(routine),
            _ => None,
        })
        .collect();
    // The arguments are worked out last first, as the games' compiler does.
    assert_eq!(calls, [2, 0, 1], "IntToString, GetFirstPC, SendMessageToPC");
    let broken = outcome("kje_broken").unwrap().unwrap_err();
    assert!(broken.starts_with("kje_broken.nss line 4:"), "{broken}");
    assert!(!folder.join("kje_broken.ncs").exists());
    let long = outcome("kje_name_far_too_long").unwrap().unwrap_err();
    assert!(long.contains("at most 16 characters"), "{long}");
    let _ = std::fs::remove_dir_all(&folder);
}

/// `level_edit`'s doors, links, ways in, outlines and area settings, on a
/// new map and an installed area made by the test (`docs/LEVEL-EDIT.md`).
#[test]
fn level_edit_ways_and_settings() {
    use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue};
    use level_edit::git::{self, Kind};
    use level_edit::settings::{AreaChange, property};
    use level_edit::template::{Change, Link, link_of};
    use level_edit::{Edit, Editor, Project, Target};

    let field = |label: &str, value: GffValue| GffField {
        label: label.as_bytes().to_vec(),
        value,
    };
    let tagged = |tag: &str| GffStruct {
        id: 0,
        fields: vec![
            field("Tag", GffValue::String(tag.as_bytes().to_vec())),
            field("GenericType", GffValue::Byte(3)),
        ],
    };
    let are = Gff {
        file_type: *b"ARE ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![field("Rooms", GffValue::List(Vec::new()))],
        },
    };
    let folder = std::env::temp_dir().join(format!("kjk-ways-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let project = Project::new_map(
        &folder,
        "k1",
        "kjetest",
        "Ways",
        ("ebo_m12aa", are.clone(), &git::empty()),
    )
    .unwrap();
    let mut editor = Editor::new(project);
    let read = |_: &str, _: fmt_odyssey::ResType| -> Option<Vec<u8>> { None };
    let taken = |_: &str| false;

    // A door, made from its template's own fields, moved like any object.
    let add = |kind: Kind, template: &str, base: Option<GffStruct>| Edit::AddObject {
        kind,
        template: template.into(),
        position: [1.0, 2.0, 0.0],
        facing: 0.0,
        base,
    };
    editor
        .apply(add(Kind::Door, "sw_door_a", Some(tagged("kje_door"))))
        .unwrap();
    editor
        .apply(add(Kind::Waypoint, "sw_wp", Some(tagged("kje_in"))))
        .unwrap();
    let door = Target::Object(Kind::Door, 0);
    editor.apply(Edit::Move(door, [3.0, 4.0, 0.0])).unwrap();
    assert_eq!(
        editor.entry(Kind::Door, 0).unwrap().position,
        [3.0, 4.0, 0.0]
    );

    // Where a door leads: the module, the waypoint, and the flags.
    let link = Link {
        module: "end_m01aa".into(),
        to: "wp_x".into(),
        to_door: false,
    };
    editor
        .change_template(door, &Change::Link(link.clone()), (&read, &taken))
        .unwrap();
    let item = git::item(&editor.project.git, Kind::Door, 0).unwrap();
    assert_eq!(link_of(item), link);
    assert_eq!(item.uint("LinkedToFlags"), Some(2));
    editor
        .change_template(door, &Change::Link(Link::default()), (&read, &taken))
        .unwrap();
    let item = git::item(&editor.project.git, Kind::Door, 0).unwrap();
    assert!(!link_of(item).leads());
    assert_eq!(item.uint("LinkedToFlags"), Some(0));
    assert!(
        editor
            .change_template(
                Target::Object(Kind::Waypoint, 0),
                &Change::Link(link.clone()),
                (&read, &taken)
            )
            .is_err(),
        "a waypoint leads nowhere"
    );
    assert_eq!(
        git::arrivals(&editor.project.git),
        [
            ("kje_door".to_string(), true),
            ("kje_in".to_string(), false)
        ]
    );

    // A trigger's outline, given where it is in the area, kept beside it.
    editor
        .apply(add(Kind::Trigger, "newgeneric", None))
        .unwrap();
    let trigger = Target::Object(Kind::Trigger, 0);
    let corners = vec![
        [0.0, 0.0, 0.0],
        [4.0, 0.0, 0.0],
        [4.0, 3.0, 0.0],
        [0.0, 3.0, 0.0],
    ];
    editor
        .apply(Edit::Outline(trigger, corners.clone()))
        .unwrap();
    let relative: Vec<[f32; 3]> = corners
        .iter()
        .map(|p| [p[0] - 1.0, p[1] - 2.0, p[2]])
        .collect();
    assert_eq!(
        git::outline(&editor.project.git, Kind::Trigger, 0),
        relative
    );
    assert!(
        editor
            .apply(Edit::Outline(trigger, corners[..2].to_vec()))
            .is_err()
    );

    // A way in: another module's door led here, in a copy of its GIT.
    let mut other = git::empty();
    git::add_from(
        &mut other,
        Kind::Door,
        ("their_door", Some(&tagged("exit"))),
        [0.0; 3],
        0.0,
    );
    let way_in = |area: &str, base: Option<Gff>| Edit::LinkOther {
        module: "end_m01aa".into(),
        area: area.into(),
        base,
        kind: Kind::Door,
        index: 0,
        link: Link {
            module: "kjetest".into(),
            to: "kje_in".into(),
            to_door: false,
        },
    };
    assert!(
        editor
            .apply(way_in("kjetest", Some(other.clone())))
            .is_err()
    );
    // An area of another level the project edits is refused too, and
    // says which level to open. Kept as another area's copy, it stopped
    // the project from being saved.
    editor.project.parked.insert(
        "danm13".into(),
        level_edit::project::Level {
            area: "m13aa".into(),
            git: git::empty(),
            kjk: level_edit::KjkArea::default(),
            are: None,
            map: None,
        },
    );
    let refused = editor.apply(way_in("M13AA", Some(other.clone())));
    assert!(
        refused
            .as_ref()
            .is_err_and(|why| why.contains("level danm13")),
        "{refused:?}"
    );
    let refused = editor.apply(Edit::AddOther {
        module: "danm13".into(),
        area: "m13aa".into(),
        base: Some(other.clone()),
        template: "newtransition".into(),
        position: [0.0; 3],
        tag: "kje_way".into(),
        link: Link::default(),
    });
    assert!(
        refused
            .as_ref()
            .is_err_and(|why| why.contains("level danm13")),
        "{refused:?}"
    );
    assert!(editor.project.others.is_empty());
    editor.project.parked.clear();
    editor.apply(way_in("m01aa", Some(other.clone()))).unwrap();
    let held = &editor.project.others["m01aa"];
    assert_eq!(held.module, "end_m01aa");
    let exits = git::exits(&held.git);
    assert_eq!(exits.len(), 1);
    assert_eq!(exits[0].3.module, "kjetest");
    assert_eq!(exits[0].3.to, "kje_in");

    // The area's settings: music in the GIT, fog in the ARE, a module script
    // in the map's module.ifo.
    let area = |change| Edit::Area { change, base: None };
    editor
        .apply(area(AreaChange::Property("MusicDay".into(), 3)))
        .unwrap();
    editor
        .apply(area(AreaChange::Are("SunFogOn".into(), GffValue::Byte(1))))
        .unwrap();
    editor
        .apply(area(AreaChange::ModuleScript(
            "Mod_OnModLoad".into(),
            "kje_load".into(),
        )))
        .unwrap();
    assert!(
        editor
            .apply(area(AreaChange::Are("SunFogOn".into(), GffValue::Int(1))))
            .is_err(),
        "a field keeps its type"
    );
    assert_eq!(property(&editor.project.git, "MusicDay"), 3);
    let map = editor.project.map.as_ref().unwrap();
    assert_eq!(map.are.root.uint("SunFogOn"), Some(1));
    assert_eq!(
        map.ifo("kjetest", "kjetest").root.resref("Mod_OnModLoad"),
        Some("kje_load".to_string())
    );

    // Saved and read back; the way in given back leaves the folder.
    editor.project.save("test").unwrap();
    assert!(folder.join("m01aa.git").is_file());
    let opened = Project::open(&folder).unwrap();
    assert_eq!(opened.others, editor.project.others);
    assert_eq!(property(&opened.git, "MusicDay"), 3);
    assert_eq!(
        opened.map.as_ref().unwrap().module_scripts,
        editor.project.map.as_ref().unwrap().module_scripts
    );
    editor.apply(Edit::DropOther("m01aa".into())).unwrap();
    editor.project.save("test").unwrap();
    assert!(!folder.join("m01aa.git").exists());
    editor.undo();
    assert!(editor.project.others.contains_key("m01aa"));

    // An installed area's ARE is changed in the project's copy, made from
    // the install's at the first change.
    let installed = folder.join("installed");
    let project = Project::new(&installed, "k1", "ebo_m12aa", "m12aa", git::empty());
    assert!(project.are.is_none());
    project.save("test").unwrap();
    let mut editor = Editor::new(project);
    editor
        .apply(Edit::Area {
            change: AreaChange::Are("SunFogFar".into(), GffValue::Float(40f32.to_bits())),
            base: Some(are.clone()),
        })
        .unwrap();
    editor.project.save("test").unwrap();
    let opened = Project::open(&installed).unwrap();
    assert_eq!(
        opened
            .are
            .as_ref()
            .and_then(|are| are.root.float("SunFogFar")),
        Some(40.0)
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// `level_edit::blocks`: an event's logic blocks written as a script and
/// read back, and every kind of block compiled against the routines it
/// calls (`docs/LEVEL-EDIT.md`).
#[test]
fn level_edit_logic_blocks() {
    use level_edit::blocks::{self, Block, KINDS};

    let block = |key: &str, values: &[&str]| Block {
        key: key.into(),
        values: values.iter().map(|value| value.to_string()).collect(),
    };
    let list = vec![
        block("once", &[]),
        block("message", &["He said \"hello\" \\ left"]),
        block("give_item", &["g_w_blstrpstl001", "2"]),
        block("if_boolean", &["K_STAR_MAP", "1"]),
        block("talk", &["kje_talk", ""]),
    ];
    let written = blocks::write(&list);
    assert!(blocks::is_blocks(&written));
    assert_eq!(
        blocks::read(&written),
        Some(list.clone()),
        "the blocks read back, quotes and all"
    );
    assert!(
        blocks::problems(&list).is_empty(),
        "{:?}",
        blocks::problems(&list)
    );
    assert!(
        written.contains("SendMessageToPC(GetFirstPC(), \"He said \\\"hello\\\" \\\\ left\");")
    );
    assert!(written.contains(
        "AssignCommand(OBJECT_SELF, ActionStartConversation(GetFirstPC(), \"kje_talk\"));"
    ));
    assert_eq!(
        blocks::read("void main() {}\n"),
        None,
        "a script written by hand has no blocks"
    );

    // What is wrong is said, and the script is written all the same.
    let wrong = vec![
        block("give_credits", &["lots"]),
        block("open_door", &[""]),
        block("fly", &[]),
    ];
    let problems = blocks::problems(&wrong);
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(blocks::write(&wrong).contains("GiveGoldToCreature(GetFirstPC(), 0);"));

    // Every kind compiles against the routines it calls.
    let catalog = script_ncs::Catalog::parse(
        "int TRUE = 1;\nint FALSE = 0;\nint STANDARD_FACTION_HOSTILE_1 = 1;\n\
         // 0\nvoid AssignCommand(object oActionSubject, action aActionToAssign);\n\
         // 1\nvoid ActionOpenDoor(object oDoor);\n\
         // 2\nvoid ActionCloseDoor(object oDoor);\n\
         // 3\nobject GetObjectByTag(string sTag, int nNth = 0);\n\
         // 4\nvoid ActionStartConversation(object oObjectToConverse, string sDialogResRef = \"\");\n\
         // 5\nvoid SetLocked(object oTarget, int bLocked);\n\
         // 6\nobject GetFirstPC();\n\
         // 7\nvoid SendMessageToPC(object oPlayer, string szMessage);\n\
         // 8\nint GetGlobalBoolean(string sIdentifier);\n\
         // 9\nvoid SetGlobalBoolean(string sIdentifier, int nValue);\n\
         // 10\nint GetGlobalNumber(string sIdentifier);\n\
         // 11\nvoid SetGlobalNumber(string sIdentifier, int nValue);\n\
         // 12\nobject CreateItemOnObject(string sItemTemplate, object oTarget = OBJECT_SELF, int nStackSize = 1);\n\
         // 13\nvoid GiveGoldToCreature(object oCreature, int nGP);\n\
         // 14\nvoid GiveXPToCreature(object oCreature, int nXpAmount);\n\
         // 15\nvoid AddJournalQuestEntry(string szPlotID, int nState, int bAllowOverrideHigher = FALSE);\n\
         // 16\nvoid ChangeToStandardFaction(object oCreatureToChange, int nStandardFaction);\n\
         // 17\nvoid DestroyObject(object oDestroy, float fDelay = 0.0f);\n\
         // 18\nvoid StartNewModule(string sModuleName, string sWayPoint = \"\");\n\
         // 19\nint GetLocalBoolean(object oObject, int nIndex);\n\
         // 20\nvoid SetLocalBoolean(object oObject, int nIndex, int nValue);\n\
         // 21\nint GetIsObjectValid(object oObject);\n\
         // 22\nobject GetItemPossessedBy(object oCreature, string sItemTag);\n",
    )
    .expect("the test's catalog reads");
    let every: Vec<Block> = KINDS
        .iter()
        .map(|kind| {
            let mut made = Block::new(kind);
            for value in &mut made.values {
                if value.is_empty() {
                    *value = "kje_thing".into();
                }
            }
            made
        })
        .collect();
    let script = blocks::write(&every);
    let none = |_: &str| -> Option<Vec<u8>> { None };
    let compiled = script_ncs::compile::compile("kjb_1", script.as_bytes(), &none, &catalog);
    assert!(compiled.is_ok(), "{compiled:?}\n{script}");

    // A value with a line break, a carriage return and a tab is written on
    // one line of the header and in one string of the code. A backslash
    // before the letter n stays those two characters. The blocks read
    // back, the script compiles, and the compiled script holds the text
    // with its line break. The line break used to end the header's line
    // and the string, so the script did not compile.
    let said = "Line one\r\nLine two\tC:\\new \"here\"";
    let broken = vec![block("message", &[said])];
    let script = blocks::write(&broken);
    assert_eq!(script.matches("//@block").count(), 1, "{script}");
    assert!(
        script.lines().all(|line| !line.starts_with("Line two")),
        "{script}"
    );
    assert_eq!(blocks::read(&script), Some(broken));
    let compiled = script_ncs::compile::compile("kjb_1", script.as_bytes(), &none, &catalog)
        .unwrap_or_else(|error| panic!("{error}\n{script}"));
    let held = level_edit::links::strings(&compiled.write());
    assert!(held.iter().any(|text| text == said), "{held:?}");
    assert_eq!(blocks::fresh_name(|name| name == "kjb_1"), "kjb_2");
}

/// `level_edit::dialog`: a conversation made and changed in the level
/// editor, read as the walk reads it, and kept by a project
/// (`docs/LEVEL-EDIT.md`).
///
/// A link that is moved up or down is found at its new place. The first
/// link has no place above it and the last none below. The last of three
/// replies, moved up twice by its new place each time, is the first.
#[test]
fn level_edit_conversations() {
    use fmt_odyssey::gff::Gff;
    use level_edit::dialog::{self, Edit as Talk, LinkAt, Side};
    use level_edit::{Edit, Editor, Project, git};

    let mut gff = dialog::empty();
    let mut apply = |change: Talk| dialog::apply(&mut gff, &change).unwrap();
    // A start, two replies under it, and a line under the first reply.
    assert_eq!(apply(Talk::Add { under: None }), Some((Side::Entry, 0)));
    apply(Talk::Text(Side::Entry, 0, "The box hums.".into()));
    assert_eq!(
        apply(Talk::Add {
            under: Some((Side::Entry, 0))
        }),
        Some((Side::Reply, 0))
    );
    apply(Talk::Text(Side::Reply, 0, "Open it.".into()));
    assert_eq!(
        apply(Talk::Add {
            under: Some((Side::Entry, 0))
        }),
        Some((Side::Reply, 1))
    );
    apply(Talk::Text(Side::Reply, 1, "Leave it.".into()));
    assert_eq!(
        apply(Talk::Add {
            under: Some((Side::Reply, 0))
        }),
        Some((Side::Entry, 1))
    );
    apply(Talk::Text(Side::Entry, 1, "A gizka hops out.".into()));
    apply(Talk::Speaker(Side::Entry, 1, "gizka".into()));
    apply(Talk::Script(Side::Entry, 1, "kje_gizka".into()));
    apply(Talk::Condition(
        LinkAt::From(Side::Entry, 0, 1),
        "kje_if_brave".into(),
    ));
    apply(Talk::Quest(Side::Entry, 1, "kje_box".into(), 10));
    apply(Talk::End("kje_done".into()));
    // The second reply goes on at the first line again, shown above.
    apply(Talk::LinkTo {
        from: Some((Side::Reply, 1)),
        to: 0,
    });

    let read = dialog::read(&gff);
    assert_eq!(read.starts.len(), 1);
    assert_eq!(read.entries.len(), 2);
    assert_eq!(read.replies.len(), 2);
    let said = |node: &fmt_odyssey::dlg::Node| dialog::text_of(node, &|_| None);
    assert_eq!(said(&read.entries[0]), "The box hums.");
    assert_eq!(
        read.entries[0].text.strref,
        u32::MAX,
        "the line's own text, no talk-table line"
    );
    assert_eq!(
        read.entries[0]
            .links
            .iter()
            .map(|link| link.index)
            .collect::<Vec<_>>(),
        [0, 1]
    );
    assert_eq!(read.entries[0].links[1].active.script, "kje_if_brave");
    assert_eq!(read.entries[1].speaker, "gizka");
    assert_eq!(read.entries[1].script.script, "kje_gizka");
    assert_eq!(
        (read.entries[1].quest.as_str(), read.entries[1].quest_entry),
        ("kje_box", 10)
    );
    assert_eq!(read.on_end, "kje_done");
    assert!(
        read.replies[1].links[0].is_child,
        "a link back is a child link"
    );
    assert!(
        dialog::problems(&gff).is_empty(),
        "{:?}",
        dialog::problems(&gff)
    );

    // The order of the replies, a link taken away, a node deleted with
    // every link to it and the links past it renumbered.
    dialog::apply(&mut gff, &Talk::Shift(LinkAt::From(Side::Entry, 0, 1), -1)).unwrap();
    assert_eq!(
        dialog::read(&gff).entries[0]
            .links
            .iter()
            .map(|link| link.index)
            .collect::<Vec<_>>(),
        [1, 0]
    );
    assert!(dialog::apply(&mut gff, &Talk::Shift(LinkAt::From(Side::Entry, 0, 0), -1)).is_err());
    // A link that is moved is found at its new place (`LinkAt::shifted`).
    // The first link has no place above it, the last none below, and a
    // link the list does not have has none.
    let first = LinkAt::From(Side::Entry, 0, 0);
    assert_eq!(first.shifted(1, 2), Some(LinkAt::From(Side::Entry, 0, 1)));
    assert_eq!(first.shifted(-1, 2), None);
    assert_eq!(LinkAt::From(Side::Entry, 0, 1).shifted(1, 2), None);
    assert_eq!(LinkAt::Start(1).shifted(-1, 3), Some(LinkAt::Start(0)));
    assert_eq!(LinkAt::Start(2).shifted(1, 3), None);
    assert_eq!(LinkAt::Start(3).shifted(-1, 3), None);
    // The last of three replies, moved up twice by its new place each
    // time, is the first. Moved twice by its old place, it was back where
    // it started.
    let mut three = dialog::empty();
    dialog::apply(&mut three, &Talk::Add { under: None }).unwrap();
    for _ in 0..3 {
        let under = Some((Side::Entry, 0));
        dialog::apply(&mut three, &Talk::Add { under }).unwrap();
    }
    let mut at = LinkAt::From(Side::Entry, 0, 2);
    for _ in 0..2 {
        let to = at.shifted(-1, 3).unwrap();
        dialog::apply(&mut three, &Talk::Shift(at, -1)).unwrap();
        at = to;
    }
    assert_eq!(at, first);
    assert_eq!(
        dialog::read(&three).entries[0]
            .links
            .iter()
            .map(|link| link.index)
            .collect::<Vec<_>>(),
        [2, 0, 1]
    );
    assert!(dialog::apply(&mut three, &Talk::Shift(at, -1)).is_err());
    dialog::apply(&mut gff, &Talk::Delete(Side::Reply, 0)).unwrap();
    let read = dialog::read(&gff);
    assert_eq!(read.replies.len(), 1);
    assert_eq!(said(&read.replies[0]), "Leave it.");
    assert_eq!(
        read.entries[0]
            .links
            .iter()
            .map(|link| link.index)
            .collect::<Vec<_>>(),
        [0],
        "the link to the deleted reply is gone, the one past it moved down"
    );
    dialog::apply(&mut gff, &Talk::Unlink(LinkAt::From(Side::Entry, 0, 0))).unwrap();
    assert!(dialog::read(&gff).entries[0].links.is_empty());
    assert!(dialog::apply(&mut gff, &Talk::Text(Side::Reply, 7, "no".into())).is_err());
    assert!(
        dialog::apply(
            &mut gff,
            &Talk::Script(Side::Entry, 0, "a_name_far_too_long".into())
        )
        .is_err()
    );

    // The file reads back as written.
    let again = Gff::parse(&gff.write()).unwrap();
    assert_eq!(again, gff);
    assert_eq!(
        fmt_odyssey::dlg::Dlg::parse(&gff.write()).unwrap(),
        dialog::read(&gff)
    );

    // A project keeps its conversations, undo takes one back, and a
    // conversation taken out of the project leaves its folder.
    let folder = std::env::temp_dir().join(format!("kjk-conversations-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut editor = Editor::new(Project::new(
        &folder,
        "k1",
        "ebo_m12aa",
        "m12aa",
        git::empty(),
    ));
    editor
        .apply(Edit::NewConversation {
            name: "kje_box".into(),
            base: Some(gff.clone()),
        })
        .unwrap();
    assert!(
        editor
            .apply(Edit::NewConversation {
                name: "kje_box".into(),
                base: None,
            })
            .is_err()
    );
    editor
        .apply(Edit::Conversation(
            "kje_box".into(),
            Talk::Add { under: None },
        ))
        .unwrap();
    assert_eq!(
        dialog::read(&editor.project.conversations["kje_box"])
            .starts
            .len(),
        2
    );
    editor.undo();
    assert_eq!(editor.project.conversations["kje_box"], gff);
    editor.project.save("test").unwrap();
    assert!(folder.join("kje_box.dlg").is_file());
    let opened = Project::open(&folder).unwrap();
    assert_eq!(opened.conversations, editor.project.conversations);
    editor
        .apply(Edit::DropConversation("kje_box".into()))
        .unwrap();
    editor.project.save("test").unwrap();
    assert!(!folder.join("kje_box.dlg").exists());
    let _ = std::fs::remove_dir_all(&folder);
}

/// `level_edit::fields`: a creature's, a store's and an encounter's
/// template changed in the level editor beyond its scripts, read back, and
/// the encounter read as kjk's module reader reads it
/// (`docs/LEVEL-EDIT.md`).
#[test]
fn level_edit_templates() {
    use asset_odyssey::made::{blank_module, node, resref};
    use asset_odyssey::module::{Kind as IrKind, ModuleIr};
    use fmt_odyssey::ResType;
    use fmt_odyssey::gff::{Gff, GffValue, LocString};
    use level_edit::fields::{self, FieldChange, Spawn};
    use level_edit::{Change, Edit, Editor, Kind, Project, Target, git};

    let made = |file_type: &[u8; 4], fields: Vec<(&str, GffValue)>| Gff {
        file_type: *file_type,
        root: node(fields),
    };
    let utc = made(
        b"UTC ",
        vec![
            ("TemplateResRef", resref("n_guard")),
            (
                "FirstName",
                GffValue::LocString(LocString {
                    strref: 100,
                    strings: Vec::new(),
                }),
            ),
            ("Appearance_Type", GffValue::Word(1)),
            ("Str", GffValue::Byte(10)),
            ("ChallengeRating", GffValue::Float(1.0f32.to_bits())),
            (
                "ClassList",
                GffValue::List(vec![node(vec![
                    ("Class", GffValue::Int(0)),
                    ("ClassLevel", GffValue::Short(1)),
                ])]),
            ),
            ("ScriptHeartbeat", resref("")),
        ],
    );
    let utm = made(
        b"UTM ",
        vec![
            ("ResRef", resref("m_store")),
            ("MarkUp", GffValue::Int(100)),
            ("BuySellFlag", GffValue::Byte(3)),
            ("OnOpenStore", resref("")),
        ],
    );
    let ute = made(
        b"UTE ",
        vec![
            ("TemplateResRef", resref("e_kath")),
            ("Active", GffValue::Byte(1)),
            ("MaxCreatures", GffValue::Int(4)),
            ("OnEntered", resref("")),
        ],
    );
    let install = [
        ("n_guard", ResType::UTC, utc.write()),
        ("m_store", ResType::UTM, utm.write()),
        ("e_kath", ResType::UTE, ute.write()),
    ];
    let read = |name: &str, restype: ResType| {
        install
            .iter()
            .find(|(had, of, _)| *had == name && *of == restype)
            .map(|(_, _, bytes)| bytes.clone())
    };
    let taken = |name: &str| install.iter().any(|(had, _, _)| *had == name);

    let folder = std::env::temp_dir().join(format!("kjk-templates-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut editor = Editor::new(Project::new(
        &folder,
        "k1",
        "ebo_m12aa",
        "m12aa",
        git::empty(),
    ));
    for (kind, template) in [
        (Kind::Creature, "n_guard"),
        (Kind::Store, "m_store"),
        (Kind::Encounter, "e_kath"),
    ] {
        editor
            .apply(Edit::AddObject {
                kind,
                template: template.into(),
                position: [5.0, 5.0, 0.0],
                facing: 0.0,
                base: None,
            })
            .unwrap();
    }
    let without = editor.project.clone();
    let change = |editor: &mut Editor, target: Target, change: Change| {
        editor.change_template(target, &change, (&read, &taken))
    };
    let field = Change::Field;

    // A project of two levels shares its templates. A change on the second
    // level keeps the copy that the first level alone uses, in the project
    // and in its folder once saved. An object of the second level made from
    // the first level's copy gets a copy of its own when it is changed, and
    // the first level's stays as it was.
    {
        let folder = std::env::temp_dir().join(format!("kjk-templates-two-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut editor = Editor::new(Project::new(
            &folder,
            "k1",
            "ebo_m12aa",
            "m12aa",
            git::empty(),
        ));
        let guard = |editor: &mut Editor, template: &str| {
            editor
                .apply(Edit::AddObject {
                    kind: Kind::Creature,
                    template: template.into(),
                    position: [5.0, 5.0, 0.0],
                    facing: 0.0,
                    base: None,
                })
                .unwrap();
        };
        let strength = |value: f64| field(FieldChange::Number("Str".into(), value));
        let template_of =
            |editor: &Editor, index: usize| editor.entry(Kind::Creature, index).unwrap().template;
        guard(&mut editor, "n_guard");
        change(
            &mut editor,
            Target::Object(Kind::Creature, 0),
            strength(18.0),
        )
        .unwrap();
        let first = template_of(&editor, 0);
        assert!(editor.project.templates.contains_key(&first));
        (editor.project)
            .switch_to("tar_m02aa", || Ok(("m02aa".into(), git::empty())))
            .unwrap();
        guard(&mut editor, "n_guard");
        change(
            &mut editor,
            Target::Object(Kind::Creature, 0),
            strength(12.0),
        )
        .unwrap();
        let second = template_of(&editor, 0);
        assert_ne!(first, second);
        assert!(
            editor.project.templates.contains_key(&first),
            "the parked level's template after a change on another level"
        );
        // Shared by an object of each level, then changed on the second.
        guard(&mut editor, &first);
        assert_eq!(editor.users(&first), 2);
        let before = editor.project.templates[&first].gff.clone();
        change(
            &mut editor,
            Target::Object(Kind::Creature, 1),
            strength(5.0),
        )
        .unwrap();
        assert_ne!(template_of(&editor, 1), first, "a copy of its own");
        assert_eq!(editor.project.templates[&first].gff, before);
        editor.project.save("test").unwrap();
        for template in [&first, &second] {
            assert!(
                folder.join(format!("{template}.utc")).is_file(),
                "{template}.utc"
            );
        }

        // A project keeps one template of a name, whatever its kind. An
        // item is not given the name of a creature's copy. An item taken
        // out, and a placeable's template brought in under its name, leave
        // one file. Two files of one name are refused when the project is
        // opened.
        let of_kind = |restype: ResType, file_type: &[u8; 4]| {
            Box::new(level_edit::template::Template {
                restype,
                from: "g_i_thing".into(),
                gff: made(file_type, vec![("TemplateResRef", resref("g_i_thing"))]),
            })
        };
        let taken = editor.apply(Edit::SetTemplate {
            name: first.clone(),
            template: of_kind(ResType::UTI, b"UTI "),
        });
        assert!(
            taken.is_err_and(|why| why.contains("keeps one template of a name")),
            "an item named as a creature's copy"
        );
        assert_eq!(editor.project.templates[&first].restype, ResType::UTC);
        // No item is named as the journal is. The journal is one of the
        // project's templates, so an item of its name left the project
        // with no way to a quest.
        let item = made(b"UTI ", vec![("TemplateResRef", resref("g_i_thing"))]);
        let journal = level_edit::journal::NAME;
        assert!(level_edit::items::name_problem(journal).is_some());
        assert!(level_edit::items::new_item(&item, journal).is_err());
        assert!(level_edit::items::new_item(&item, "kje_global").is_ok());
        let named = |template| Edit::SetTemplate {
            name: "kje_thing".into(),
            template,
        };
        editor.apply(named(of_kind(ResType::UTI, b"UTI "))).unwrap();
        editor.project.save("test").unwrap();
        assert!(folder.join("kje_thing.uti").is_file());
        editor
            .apply(Edit::DropTemplate("kje_thing".into()))
            .unwrap();
        editor
            .apply(Edit::ImportTemplate {
                name: "kje_thing".into(),
                template: of_kind(ResType::UTP, b"UTP "),
            })
            .unwrap();
        editor.project.save("test").unwrap();
        assert!(folder.join("kje_thing.utp").is_file());
        assert!(
            !folder.join("kje_thing.uti").exists(),
            "the item's file left behind"
        );
        assert!(Project::open(&folder).is_ok());
        std::fs::write(folder.join("kje_thing.utc"), utc.write()).unwrap();
        let two = Project::open(&folder).err();
        assert!(
            (two.as_ref()).is_some_and(|why| why.contains("two templates named kje_thing")),
            "{two:?}"
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    // A creature: its numbers keep the way the template stores them, its
    // name becomes its own text, and its lists change.
    let creature = Target::Object(Kind::Creature, 0);
    for one in [
        FieldChange::Number("Appearance_Type".into(), 7.0),
        FieldChange::Number("Str".into(), 18.0),
        FieldChange::Number("ChallengeRating".into(), 3.5),
        FieldChange::Number("FactionID".into(), 1.0),
        FieldChange::Name("FirstName".into(), "Gizka Tamer".into()),
        FieldChange::Class(0, Some((2, 4))),
        FieldChange::Class(1, Some((3, 2))),
        FieldChange::Class(2, Some((1, 1))),
        FieldChange::Power(1, 5, true),
        FieldChange::Power(1, 9, true),
        FieldChange::Power(1, 5, false),
        FieldChange::Feat(11, true),
        FieldChange::Feat(12, true),
        FieldChange::Feat(11, false),
        FieldChange::Skill(2, 6),
        FieldChange::Equip(4, "g_w_blstrpstl001".into()),
        FieldChange::Equip(1, "g_a_clothes01".into()),
        FieldChange::Equip(4, "g_w_lghtsbr01".into()),
        FieldChange::Equip(1, String::new()),
    ] {
        change(&mut editor, creature, field(one.clone()))
            .unwrap_or_else(|why| panic!("{one:?}: {why}"));
    }
    change(
        &mut editor,
        creature,
        Change::AddItem("g_i_medeqpmnt01".into()),
    )
    .unwrap();
    change(
        &mut editor,
        creature,
        field(FieldChange::ItemFlag(0, "Dropable", true)),
    )
    .unwrap();
    for refused in [
        FieldChange::Number("Str".into(), 0.0),
        FieldChange::Number("Gender".into(), 1.0),
        FieldChange::Class(5, None),
        FieldChange::Class(3, Some((1, 1))),
        FieldChange::Power(4, 1, true),
        FieldChange::Skill(8, 1),
        FieldChange::Equip(2, "g_w_lghtsbr01".into()),
        FieldChange::ItemFlag(0, "Infinite", true),
        FieldChange::Spawn(0, None),
    ] {
        assert!(
            change(&mut editor, creature, field(refused.clone())).is_err(),
            "{refused:?}"
        );
    }
    let gff = editor
        .project
        .templates
        .values()
        .find(|made| made.from == "n_guard")
        .expect("the creature's own template")
        .gff
        .clone();
    assert_eq!(gff.root.get("Appearance_Type"), Some(&GffValue::Word(7)));
    assert_eq!(gff.root.get("Str"), Some(&GffValue::Byte(18)));
    assert_eq!(fields::number_of(&gff, "ChallengeRating"), Some(3.5));
    assert_eq!(
        gff.root.get("FactionID"),
        Some(&GffValue::Word(1)),
        "a number the template lacks is stored as the table says"
    );
    assert_eq!(fields::name_of(&gff, "FirstName", &|_| None), "Gizka Tamer");
    assert_eq!(
        fields::classes(&gff),
        [(2, 4, vec![]), (3, 2, vec![9]), (1, 1, vec![])]
    );
    assert_eq!(fields::feats(&gff), [12]);
    assert_eq!(fields::skills(&gff), [0, 0, 6]);
    assert_eq!(fields::equipped(&gff), [(4, "g_w_lghtsbr01".to_string())]);
    assert_eq!(gff.root.list("Equip_ItemList")[0].id, 1 << 4);
    assert_eq!(level_edit::template::items(&gff), ["g_i_medeqpmnt01"]);
    assert!(fields::item_flag(&gff, 0, "Dropable"));

    // A store: its prices, its name and its stock.
    let store = Target::Object(Kind::Store, 0);
    for one in [
        FieldChange::Number("MarkUp".into(), 150.0),
        FieldChange::Number("BuySellFlag".into(), 1.0),
        FieldChange::Name("LocName".into(), "Gizka Goods".into()),
    ] {
        change(&mut editor, store, field(one)).unwrap();
    }
    change(&mut editor, store, Change::AddItem("g_i_credits001".into())).unwrap();
    change(
        &mut editor,
        store,
        field(FieldChange::ItemFlag(0, "Infinite", true)),
    )
    .unwrap();
    for refused in [
        FieldChange::Feat(1, true),
        FieldChange::Number("MarkUp".into(), 5000.0),
        FieldChange::ItemFlag(0, "Dropable", true),
    ] {
        assert!(
            change(&mut editor, store, field(refused.clone())).is_err(),
            "{refused:?}"
        );
    }
    let gff = editor
        .project
        .templates
        .values()
        .find(|made| made.from == "m_store")
        .expect("the store's own template")
        .gff
        .clone();
    assert_eq!(gff.root.get("MarkUp"), Some(&GffValue::Int(150)));
    assert_eq!(gff.root.get("BuySellFlag"), Some(&GffValue::Byte(1)));
    assert_eq!(fields::name_of(&gff, "LocName", &|_| None), "Gizka Goods");
    assert!(fields::item_flag(&gff, 0, "Infinite"));

    // An encounter: its numbers, its creatures and its spawn points.
    let encounter = Target::Object(Kind::Encounter, 0);
    let spawn = |template: &str, cr: f32, single: bool| Spawn {
        template: template.into(),
        cr,
        single,
    };
    for one in [
        FieldChange::Number("MaxCreatures".into(), 6.0),
        FieldChange::Number("Active".into(), 0.0),
        FieldChange::Spawn(0, Some(spawn("n_kath", 2.0, false))),
        FieldChange::Spawn(1, Some(spawn("n_kath_alpha", 4.0, true))),
        FieldChange::Spawn(0, Some(spawn("n_kath", 1.5, false))),
        FieldChange::Spawn(2, Some(spawn("n_gone", 1.0, false))),
        FieldChange::Spawn(2, None),
    ] {
        change(&mut editor, encounter, field(one)).unwrap();
    }
    for refused in [
        FieldChange::Spawn(5, None),
        FieldChange::Equip(4, "g_w_lghtsbr01".into()),
    ] {
        assert!(
            change(&mut editor, encounter, field(refused.clone())).is_err(),
            "{refused:?}"
        );
    }

    // A number is refused when its field does not hold it. A creature's
    // race is one byte: 255 is taken and 256 is not. It used to be taken
    // up to 65535 and stored as 255. A template that keeps its faction in
    // one byte, where most keep it in two, refuses 300 and keeps the
    // faction it had.
    let mut narrow = made(b"UTC ", vec![("FactionID", GffValue::Byte(1))]);
    let set = |gff: &mut Gff, label: &str, value: f64| {
        fields::apply(gff, ResType::UTC, &FieldChange::Number(label.into(), value))
    };
    set(&mut narrow, "Race", 255.0).unwrap();
    assert!(set(&mut narrow, "Race", 256.0).is_err());
    assert_eq!(narrow.root.get("Race"), Some(&GffValue::Byte(255)));
    assert!(set(&mut narrow, "FactionID", 300.0).is_err());
    assert_eq!(narrow.root.get("FactionID"), Some(&GffValue::Byte(1)));
    set(&mut narrow, "FactionID", 200.0).unwrap();
    assert_eq!(narrow.root.get("FactionID"), Some(&GffValue::Byte(200)));
    // A class has 1 to 32767 levels. No level and one over 32767, which
    // was written as a negative number, are refused.
    let levels = |gff: &mut Gff, levels: u16| {
        fields::apply(gff, ResType::UTC, &FieldChange::Class(0, Some((2, levels))))
    };
    for wrong in [0, 32768, 65535] {
        assert!(levels(&mut narrow, wrong).is_err(), "{wrong} levels");
    }
    levels(&mut narrow, 32767).unwrap();
    assert_eq!(fields::classes(&narrow), [(2, 32767, vec![])]);
    // A spawned creature's challenge rating is a number of 0 or more.
    let mut spawns = made(b"UTE ", Vec::new());
    let rated = |gff: &mut Gff, cr: f32| {
        let change = FieldChange::Spawn(0, Some(spawn("n_kath", cr, false)));
        fields::apply(gff, ResType::UTE, &change)
    };
    for wrong in [f32::NAN, f32::INFINITY, -1.0] {
        assert!(rated(&mut spawns, wrong).is_err(), "a rating of {wrong}");
    }
    rated(&mut spawns, 0.0).unwrap();
    let points = vec![
        ([6.0, 5.0, 0.0], 0.0),
        ([4.0, 5.0, 0.0], std::f32::consts::PI),
    ];
    editor
        .apply(Edit::SpawnPoints(encounter, points.clone()))
        .unwrap();
    assert!(
        editor
            .apply(Edit::SpawnPoints(
                Target::Object(Kind::Store, 0),
                points.clone()
            ))
            .is_err(),
        "only an encounter has spawn points"
    );
    assert_eq!(git::spawn_points(&editor.project.git, 0), points);
    assert_eq!(
        git::outline(&editor.project.git, Kind::Encounter, 0).len(),
        4,
        "a new encounter has a square outline"
    );

    // kjk's module reader reads the encounter as the editor wrote it.
    let ute_name = editor.entry(Kind::Encounter, 0).unwrap().template;
    let mut files = blank_module(Vec::new(), &["Room_A"]);
    files
        .0
        .insert("area.git".into(), editor.project.git.write());
    files.0.insert(
        format!("{ute_name}.ute"),
        editor.project.templates[&ute_name].gff.write(),
    );
    let module = ModuleIr::build("blank", &files).expect("the module builds");
    let read_back = module.areas[0]
        .instances
        .iter()
        .find(|instance| instance.kind == IrKind::Encounter)
        .and_then(|instance| instance.encounter.clone())
        .expect("the encounter reads");
    assert!(!read_back.active);
    assert_eq!(read_back.max_creatures, 6);
    let creatures: Vec<(&str, f32, bool)> = read_back
        .creatures
        .iter()
        .map(|creature| (creature.template.as_str(), creature.cr, creature.single))
        .collect();
    assert_eq!(
        creatures,
        [("n_kath", 1.5, false), ("n_kath_alpha", 4.0, true)]
    );
    assert_eq!(read_back.spawn_points, points);

    // The project keeps the three templates, they read back as written,
    // and undo takes every change away.
    editor.save("approved test").unwrap();
    assert_eq!(
        Project::open(&folder).unwrap().templates,
        editor.project.templates
    );
    for (name, made) in &editor.project.templates {
        let file = format!("{name}.{}", level_edit::template::extension(made.restype));
        assert!(folder.join(&file).is_file(), "{file}");
    }
    while editor.project != without && editor.undo() {}
    assert_eq!(editor.project, without);
    let _ = std::fs::remove_dir_all(&folder);
}

/// `level_edit::project`'s levels: a project of the install that edits
/// several levels, each with its own objects and kjk-only content, kept
/// in its folder, reopened on any of them, and refused for a new map
/// (`docs/LEVEL-EDIT.md`).
#[test]
fn level_edit_levels() {
    use fmt_odyssey::gff::Gff;
    use level_edit::area::{BoxRole, CollisionBox, KjkArea};
    use level_edit::project::{OtherArea, kjk_file};
    use level_edit::{Kind, Project, git};

    let folder = std::env::temp_dir().join(format!("kjk-levels-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let shape = |name: &str| CollisionBox {
        name: name.into(),
        centre: [1.0, 2.0, 0.5],
        size: [1.0, 1.0, 1.0],
        yaw: 0.0,
        role: BoxRole::Solid,
    };
    let with_waypoint = |tag: &str| {
        let mut gff = git::empty();
        let at = git::add(
            &mut gff,
            Kind::Waypoint,
            "sw_waypoint001",
            [1.0, 1.0, 0.0],
            0.0,
        );
        git::set_entry_field(
            &mut gff,
            Kind::Waypoint,
            at,
            "Tag",
            fmt_odyssey::gff::GffValue::String(tag.as_bytes().to_vec()),
        );
        gff
    };

    // The home level: the enclave, with a box of its own.
    let mut project = Project::new(&folder, "k1", "danm13", "m13aa", git::empty());
    project.kjk.boxes.push(shape("home_box"));
    // The courtyard's doors were changed before it became a level: its
    // copy of them becomes the level's GIT.
    project.others.insert(
        "m14aa".into(),
        OtherArea {
            module: "danm14aa".into(),
            git: with_waypoint("from_others"),
        },
    );
    project
        .switch_to("danm14aa", || Ok(("m14aa".into(), git::empty())))
        .unwrap();
    assert_eq!(
        (project.module.as_str(), project.area.as_str()),
        ("danm14aa", "m14aa")
    );
    assert!(
        project.others.is_empty(),
        "the doors' copy became the level"
    );
    assert_eq!(git::entries(&project.git)[0].tag, "from_others");
    assert!(
        project.kjk.boxes.is_empty(),
        "a new level starts with no kjk-only content"
    );
    project.kjk.boxes.push(shape("yard_box"));
    // A third level, made from the install's area that `fresh` gives.
    project
        .switch_to("danm14ab", || Ok(("m14ab".into(), with_waypoint("plains"))))
        .unwrap();
    assert_eq!(
        project.level_list(),
        [
            ("danm13".to_string(), "m13aa".to_string()),
            ("danm14aa".to_string(), "m14aa".to_string()),
            ("danm14ab".to_string(), "m14ab".to_string()),
        ],
        "the home level comes first"
    );
    assert_eq!(project.kjk_of("DANM13").unwrap().boxes[0].name, "home_box");
    assert_eq!(
        project.kjk_of("danm14aa").unwrap().boxes[0].name,
        "yard_box"
    );
    assert!(project.kjk_of("danm15").is_none());
    // Going back to a level takes it as it was left.
    project
        .switch_to("danm14aa", || Err("not asked for".into()))
        .unwrap();
    assert_eq!(project.kjk.boxes[0].name, "yard_box");

    // Saved: project.toml names the home level and lists the others, each
    // level has its GIT and its kjk-area file.
    project.save("approved test").unwrap();
    let text = std::fs::read_to_string(folder.join("project.toml")).unwrap();
    assert!(text.contains("module = \"danm13\""), "{text}");
    assert!(
        text.contains("levels = [[\"danm14aa\", \"m14aa\"], [\"danm14ab\", \"m14ab\"]]"),
        "{text}"
    );
    for file in [
        "m13aa.git",
        "m14aa.git",
        "m14ab.git",
        "kjk-area.toml",
        "kjk-area-m14aa.toml",
    ] {
        assert!(folder.join(file).is_file(), "{file}");
    }
    assert_eq!(kjk_file("m13aa", "M13AA"), "kjk-area.toml");
    assert_eq!(kjk_file("m13aa", "m14ab"), "kjk-area-m14ab.toml");

    // Reopened: the home level is edited, the others are parked as they
    // were saved, and the project reads back the same once on the same
    // level.
    let mut opened = Project::open(&folder).unwrap();
    assert_eq!(opened.module, "danm13");
    assert_eq!(opened.kjk.boxes[0].name, "home_box");
    assert_eq!(opened.parked["danm14aa"].kjk.boxes[0].name, "yard_box");
    assert_eq!(
        git::entries(&opened.parked["danm14ab"].git)[0].tag,
        "plains"
    );
    opened
        .switch_to("danm14aa", || Err("not asked for".into()))
        .unwrap();
    assert_eq!(opened.level_list(), project.level_list());
    assert_eq!(opened.kjk, project.kjk);
    assert_eq!(opened.git, project.git);
    assert_eq!(opened.digest(), project.digest());
    // The digest does not tell which level is being edited: it is the same
    // on each of the three.
    let before = opened.digest();
    for level in ["danm14ab", "danm13", "danm14aa"] {
        opened
            .switch_to(level, || Err("not asked for".into()))
            .unwrap();
        assert_eq!(opened.digest(), before, "edited on {level}");
    }
    // The cuts of the Jedi Academy rooms are part of it: a file of them
    // added changes it, and so does the file changed.
    let cuts = folder.join(level_edit::ja_rooms::FOLDER);
    std::fs::create_dir_all(&cuts).unwrap();
    std::fs::write(cuts.join("t1_sour.toml"), "level = \"maps/t1_sour.bsp\"\n").unwrap();
    let cut = opened.digest();
    assert_ne!(cut, before, "a file of cuts added");
    std::fs::write(
        cuts.join("t1_sour.toml"),
        "level = \"maps/t1_sour.bsp\"\n# cut again\n",
    )
    .unwrap();
    assert_ne!(opened.digest(), cut, "the file of cuts changed");
    std::fs::remove_dir_all(&cuts).unwrap();
    assert_eq!(opened.digest(), before);
    // A change to a parked level changes the digest that play keys by.
    opened.parked.get_mut("danm13").unwrap().kjk = KjkArea::default();
    assert_ne!(opened.digest(), before);

    // A level whose doors are also kept as another area's copy is refused.
    opened.others.insert(
        "m14ab".into(),
        OtherArea {
            module: "danm14ab".into(),
            git: git::empty(),
        },
    );
    assert!(opened.problems().iter().any(|problem| problem.blocks));
    assert!(opened.save("approved test").is_err());

    // A new map's project takes a level of the game beside the map.
    let mut map = Project::new_map(
        &folder.join("map"),
        "k1",
        "kje_yard",
        "The yard",
        (
            "danm14aa",
            Gff {
                file_type: *b"ARE ",
                root: git::empty().root,
            },
            &git::empty(),
        ),
    )
    .unwrap();
    assert!(
        map.switch_to("danm13", || Ok(("m13aa".into(), git::empty())))
            .is_ok()
    );
    assert!(map.is_map("kje_yard") && !map.is_map("danm13"));

    // A second new map: a save writes the module of each, the parked one's
    // too.
    let base = || Gff {
        file_type: *b"ARE ",
        root: git::empty().root,
    };
    map.add_map("kje_cave", "The cave", ("danm14aa", base(), &git::empty()))
        .unwrap();
    assert_eq!(map.module, "kje_cave");
    let written = map.save_module(&|_, _| None).unwrap();
    assert_eq!(written.len(), 2, "{written:?}");
    for module in ["kje_cave", "kje_yard"] {
        let file = folder
            .join("map")
            .join("modules")
            .join(format!("{module}.mod"));
        assert!(file.is_file(), "{module}.mod");
    }

    // A parked level is checked as the one being edited is, and its
    // problems name it: a creature with no template, and a box with a side
    // that is no number.
    assert!(!map.problems().iter().any(|problem| problem.blocks));
    git::add(
        &mut map.parked.get_mut("danm13").unwrap().git,
        level_edit::Kind::Creature,
        "",
        [1.0, 1.0, 0.0],
        0.0,
    );
    (map.parked.get_mut("kje_yard").unwrap().kjk.boxes).push(level_edit::CollisionBox {
        name: "thin".into(),
        centre: [0.0; 3],
        size: [f32::NAN, 1.0, 1.0],
        yaw: 0.0,
        role: level_edit::BoxRole::Solid,
    });
    let blocking: Vec<String> = (map.problems().into_iter())
        .filter(|problem| problem.blocks)
        .map(|problem| problem.what)
        .collect();
    for wanted in [
        "the level danm13: Creature 0 of the GIT has no template",
        "the level kje_yard: box thin has a side under",
    ] {
        assert!(
            blocking.iter().any(|what| what.starts_with(wanted)),
            "{wanted:?} among {blocking:?}"
        );
    }
    assert!(map.save("approved test").is_err());

    // A copy of the project taken into the editor (a recovery copy), as
    // one edit. A project read from a folder holds no kinds of fitting and
    // no room levels: the editor reads those from the folder's lighting
    // rules. Taken without them, the copy's content comes and the editor's
    // kinds and room levels stay. They used to be dropped either way, so
    // the ones changed since the last save did not come back.
    let kind = |reach: f32| level_edit::kinds::KindEdit {
        texture: "lda_lite01".into(),
        placeable: false,
        lamp: true,
        form: "point".into(),
        colour: [1.0, 0.9, 0.8],
        reach,
        strength: 1.0,
        cone: 0.0,
        reason: String::new(),
    };
    let levels = |level: f32| std::collections::BTreeMap::from([("m13aa_01".to_string(), level)]);
    let mut had = Project::new(&folder, "k1", "danm13", "m13aa", git::empty());
    had.kinds = vec![kind(4.0)];
    had.levels = levels(0.5);
    let mut copy = Project::new(&folder, "k1", "danm13", "m13aa", git::empty());
    copy.kjk.boxes.push(shape("recovered"));
    let mut editor = level_edit::Editor::new(had.clone());
    editor.replace_content(copy.clone(), None);
    assert_eq!(editor.project.kjk.boxes[0].name, "recovered");
    assert_eq!(
        (&editor.project.kinds, &editor.project.levels),
        (&had.kinds, &had.levels)
    );
    assert!(editor.undo());
    assert_eq!(editor.project, had);
    // Taken with the copy's own rules, the kinds and the room levels are
    // the copy's. Undo gives the editor's back, and redo the copy's.
    editor.replace_content(copy, Some((vec![kind(9.0)], levels(0.8))));
    let taken = editor.project.clone();
    assert_eq!(
        (&taken.kinds, &taken.levels),
        (&vec![kind(9.0)], &levels(0.8))
    );
    assert_eq!(taken.kjk.boxes[0].name, "recovered");
    assert!(editor.undo());
    assert_eq!(editor.project, had);
    assert!(editor.redo());
    assert_eq!(editor.project, taken);
    let _ = std::fs::remove_dir_all(&folder);
}

/// Text typed into the level editor, as a game file keeps it
/// (`level_edit::game_bytes` and `game_text`, proposed 2026-11-27, awaiting
/// approval). The games write text in Windows-1252, a byte a character. A
/// text with accented letters, curly quotes, a long dash and an ellipsis is
/// written with one byte for each of them, and a letter that code page does
/// not have is written as `?`. Every one of the 256 bytes reads as a
/// character that is written as the same byte again.
///
/// The same text is given to a conversation's line, an item's name and
/// description, a quest's name and entry, a creature's first name and a new
/// map's title. Each holds the same bytes and reads back as it was typed,
/// and a line set again to what was read holds the same bytes still. No
/// installs.
#[test]
fn level_edit_typed_text() {
    use fmt_odyssey::ResType;
    use fmt_odyssey::gff::{Gff, GffStruct};
    use level_edit::dialog::{self, Edit as Talk, Side};
    use level_edit::fields::{self, FieldChange};
    use level_edit::items::{self, ItemChange};
    use level_edit::{Project, git, journal};

    let typed = "\u{201c}Caf\u{e9}\u{201d} \u{2014} d\u{e9}j\u{e0} vu\u{2026} \u{20a4} \u{42f}";
    let bytes: Vec<u8> = vec![
        0x93, b'C', b'a', b'f', 0xE9, 0x94, b' ', 0x97, b' ', b'd', 0xE9, b'j', 0xE0, b' ', b'v',
        b'u', 0x85, b' ', b'?', b' ', b'?',
    ];
    // The lira sign and the Cyrillic letter have no byte, and read back as
    // the `?` they were written as.
    let shown = "\u{201c}Caf\u{e9}\u{201d} \u{2014} d\u{e9}j\u{e0} vu\u{2026} ? ?";
    assert_eq!(level_edit::game_bytes(typed), bytes);
    assert_eq!(level_edit::game_text(&bytes), shown);
    let all: Vec<u8> = (0..=255).collect();
    assert_eq!(level_edit::game_bytes(&level_edit::game_text(&all)), all);

    let blank = |kind: &[u8; 4]| Gff {
        file_type: *kind,
        root: GffStruct {
            id: u32::MAX,
            fields: Vec::new(),
        },
    };
    let own = |gff: &Gff, label: &str| -> Vec<u8> {
        (gff.root.locstring(label))
            .and_then(|text| text.strings.first())
            .map_or_else(Vec::new, |(_, bytes)| bytes.clone())
    };

    // A conversation's line. It was written as UTF-8 and read a byte a
    // character, so "Café" read back as "CafÃ©", and worse at each edit.
    let mut talk = dialog::empty();
    dialog::apply(&mut talk, &Talk::Add { under: None }).unwrap();
    for line in [typed, shown] {
        dialog::apply(&mut talk, &Talk::Text(Side::Entry, 0, line.into())).unwrap();
        let read = dialog::read(&talk);
        assert_eq!(read.entries[0].text.strings[0].1, bytes);
        assert_eq!(dialog::text_of(&read.entries[0], &|_| None), shown);
    }

    // An item's name and description, and a quest's name and entry. They
    // were written as Latin-1, with `?` for the quotes, the dash and the
    // ellipsis.
    let mut item = blank(b"UTI ");
    items::apply(&mut item, &ItemChange::Name(typed.into())).unwrap();
    items::apply(&mut item, &ItemChange::Text(typed.into())).unwrap();
    assert_eq!(own(&item, "LocalizedName"), bytes);
    assert_eq!(own(&item, "DescIdentified"), bytes);
    assert_eq!(items::shown(&item), (shown.to_string(), shown.to_string()));
    let mut jrl = journal::empty();
    journal::add_quest(&mut jrl, "kje_cafe", typed).unwrap();
    journal::set_entry(&mut jrl, "kje_cafe", 10, typed, false).unwrap();
    assert_eq!(
        journal::quest(&jrl, "kje_cafe"),
        Some((
            "kje_cafe".to_string(),
            shown.to_string(),
            vec![(10, shown.to_string(), false)]
        ))
    );

    // A creature's first name and a new map's title. They were written as
    // UTF-8, which the games show as two wrong letters for each accented
    // one. The project's own file keeps the title as it was typed.
    let mut creature = blank(b"UTC ");
    let named = FieldChange::Name("FirstName".into(), typed.into());
    fields::apply(&mut creature, ResType::UTC, &named).unwrap();
    assert_eq!(own(&creature, "FirstName"), bytes);
    assert_eq!(fields::name_of(&creature, "FirstName", &|_| None), shown);
    let folder = std::env::temp_dir().join(format!("kjk-typed-{}", std::process::id()));
    let base = ("danm14aa", blank(b"ARE "), &git::empty());
    let made = Project::new_map(&folder, "k1", "kje_cafe", typed, base).unwrap();
    let map = made.map.as_ref().unwrap();
    assert_eq!(map.title, typed);
    assert_eq!(own(&map.are, "Name"), bytes);
    eprintln!("typed text is written in the games' code page and reads back");
}

/// Numbers that are no real numbers in the level editor (`nan` and `inf`,
/// which TOML writes as numbers; proposed 2026-11-27, awaiting approval).
/// A project's files are not read with one: a light's place in a level's
/// kjk-only content, a new map room's turn, a point of a Jedi Academy
/// room's cut, a room's lighting level and a copy's centre. Each file reads
/// as it was written, and is refused once one number in it is `nan` or
/// `inf`.
///
/// The editor does not make an edit with one. A collision box, a prop and
/// an object are not added with such a place, turn, side or scale, nor a
/// prop with a scale outside 0.05 to 20. A trigger's outline, an
/// encounter's spawn points, the place a copy is pasted at and a lamp's
/// pitch and roll are refused the same way. The same edits with real
/// numbers are made. No installs.
#[test]
fn level_edit_real_numbers() {
    use level_edit::clip::Clip;
    use level_edit::ja_rooms::{Cut, JaRooms};
    use level_edit::lamps::PlacedLamp;
    use level_edit::lighting::OwnLighting;
    use level_edit::lights::PlacedLight;
    use level_edit::map::NewMap;
    use level_edit::{
        BoxRole, CollisionBox, Edit, Editor, Kind, KjkArea, Project, Prop, Room, Target, git,
    };

    let folder = std::env::temp_dir().join(format!("kjk-real-{}", std::process::id()));
    let (nan, inf) = (f32::NAN, f32::INFINITY);
    // `text` with its one `number` written as `wrong`.
    let spoilt = |text: &str, number: &str, wrong: &str| -> String {
        assert_eq!(text.matches(number).count(), 1, "{number} in {text}");
        text.replace(number, wrong)
    };

    // A light of a level's kjk-only content.
    let area = KjkArea {
        lights: vec![PlacedLight {
            at: [7.25, 2.0, 3.0],
            colour: [1.0, 0.5, 0.5],
            radius: 5.0,
            aim: [0.0; 3],
            cone: 0.0,
            way: [0.0; 3],
            half: 0.0,
            texture: String::new(),
            reason: String::new(),
        }],
        ..KjkArea::default()
    };
    let text = area.write();
    assert_eq!(KjkArea::parse(&text).unwrap(), area);
    assert!(KjkArea::parse(&spoilt(&text, "7.25", "nan")).is_err());

    // A new map's room, turned.
    let blank = fmt_odyssey::gff::Gff {
        file_type: *b"ARE ",
        root: git::empty().root,
    };
    let base = ("danm14aa", blank.clone(), &git::empty());
    let made = Project::new_map(&folder, "k1", "kje_real", "Real", base).unwrap();
    let mut map = made.map.clone().unwrap();
    map.rooms.push(Room {
        model: "room_a".into(),
        from: [0.0; 3],
        position: [1.0, 2.0, 0.0],
        yaw: 90.0,
        ja: None,
        dry: false,
    });
    let text = map.write();
    assert_eq!(
        NewMap::parse(&text, blank.clone()).unwrap().rooms,
        map.rooms
    );
    assert!(NewMap::parse(&spoilt(&text, "yaw = 90.0", "yaw = inf"), blank).is_err());

    // A Jedi Academy room's cut.
    let rooms = JaRooms {
        level: "maps/t1_sour.bsp".into(),
        digest: "0".into(),
        rest: "rest".into(),
        rooms: vec!["hall".into()],
        cuts: vec![Cut {
            room: 0,
            points: vec![[7.25, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
            up: 2.0,
            down: 1.0,
            margin: 0.5,
        }],
    };
    let text = rooms.write();
    assert_eq!(JaRooms::parse(&text).unwrap(), rooms);
    assert!(JaRooms::parse(&spoilt(&text, "7.25", "nan")).is_err());

    // A room's lighting level, and a copy's centre.
    let levels = std::collections::BTreeMap::from([("m13aa_01a".to_string(), 0.75)]);
    let own = OwnLighting {
        kinds: Vec::new(),
        levels: std::collections::BTreeMap::from([("danm13".to_string(), levels)]),
    };
    let text = own.write();
    assert_eq!(OwnLighting::parse(&text).unwrap(), own);
    assert!(OwnLighting::parse(&spoilt(&text, "0.75", "nan")).is_err());
    let mut editor = Editor::new(Project::new(&folder, "k1", "danm13", "m13aa", git::empty()));
    let text = Clip::of(&editor.project, &[], [7.25, 0.0, 0.0]).write();
    assert!(Clip::read(&text).is_ok());
    assert!(Clip::read(&spoilt(&text, "7.25", "inf")).is_err());

    // The edits. A side of `nan` used to pass the check of a box's least
    // side, since `nan` is not under any number.
    let shape = |centre: [f32; 3], size: [f32; 3], yaw: f32| {
        Edit::AddBox(CollisionBox {
            name: String::new(),
            centre,
            size,
            yaw,
            role: BoxRole::Solid,
        })
    };
    let prop = |position: [f32; 3], yaw: f32, scale: f32| {
        Edit::AddProp(Prop {
            name: String::new(),
            model: "models/map_objects/crate.md3".into(),
            position,
            yaw,
            scale,
            solid: false,
            kind: level_edit::PropKind::JediAcademy,
        })
    };
    let object = |kind: Kind, position: [f32; 3], facing: f32| Edit::AddObject {
        kind,
        template: "newgeneric".into(),
        position,
        facing,
        base: None,
    };
    for wrong in [
        shape([0.0; 3], [nan, 1.0, 1.0], 0.0),
        shape([nan, 0.0, 0.0], [1.0; 3], 0.0),
        shape([0.0; 3], [1.0; 3], inf),
        prop([nan, 0.0, 0.0], 0.0, 1.0),
        prop([0.0; 3], inf, 1.0),
        prop([0.0; 3], 0.0, nan),
        prop([0.0; 3], 0.0, 0.0),
        prop([0.0; 3], 0.0, 100.0),
        object(Kind::Trigger, [0.0, inf, 0.0], 0.0),
        object(Kind::Trigger, [0.0; 3], nan),
    ] {
        assert!(editor.apply(wrong.clone()).is_err(), "{wrong:?}");
    }
    let kjk = &editor.project.kjk;
    assert!(kjk.boxes.is_empty() && kjk.props.is_empty() && editor.entries().is_empty());
    editor.apply(shape([0.0; 3], [1.0; 3], 0.0)).unwrap();
    editor.apply(prop([0.0; 3], 0.0, 1.0)).unwrap();
    editor
        .apply(object(Kind::Trigger, [1.0, 2.0, 0.0], 0.0))
        .unwrap();
    editor
        .apply(object(Kind::Encounter, [1.0, 2.0, 0.0], 0.0))
        .unwrap();

    let trigger = Target::Object(Kind::Trigger, 0);
    let corners = vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 3.0, 0.0]];
    editor
        .apply(Edit::Outline(trigger, corners.clone()))
        .unwrap();
    let mut bent = corners;
    bent[1][0] = nan;
    assert!(editor.apply(Edit::Outline(trigger, bent)).is_err());
    let encounter = Target::Object(Kind::Encounter, 0);
    let points = |at: [f32; 3], facing: f32| Edit::SpawnPoints(encounter, vec![(at, facing)]);
    editor.apply(points([1.0, 1.0, 0.0], 0.0)).unwrap();
    assert!(editor.apply(points([inf, 1.0, 0.0], 0.0)).is_err());
    assert!(editor.apply(points([1.0, 1.0, 0.0], nan)).is_err());

    let clip = Clip::of(&editor.project, &[Target::Box(0)], [0.0; 3]);
    let paste = |at: [f32; 3]| Edit::Paste {
        clip: Box::new(clip.clone()),
        at,
        taken: Vec::new(),
    };
    assert!(editor.apply(paste([nan, 0.0, 0.0])).is_err());
    editor.apply(paste([1.0, 0.0, 0.0])).unwrap();
    assert_eq!(editor.project.kjk.boxes.len(), 2);

    let lamp = PlacedLamp::new("m13aa_01a", "lamp", [0.0; 3]);
    let tipped = PlacedLamp {
        pitch: nan,
        ..lamp.clone()
    };
    let rolled = PlacedLamp {
        roll: inf,
        ..lamp.clone()
    };
    assert!(editor.apply(Edit::AddLamp(tipped)).is_err());
    assert!(editor.apply(Edit::AddLamp(rolled)).is_err());
    editor.apply(Edit::AddLamp(lamp)).unwrap();
    eprintln!("no file is read and no edit is made with a number that is none");
}

/// Lamps placed by hand in the level editor (`level_edit::lamps`, proposed
/// 2026-11-23, awaiting approval; moved here from the crate's own unit
/// tests). A lamp reads back from the light data's text as it was written,
/// for its game and its area alone, and a lamp that is not tipped says
/// nothing of its pitch. An area's lamps and its lights placed by hand are
/// written to one text and keep each other. The editor places, moves,
/// turns, copies, changes and deletes lamps, refuses a lamp without a model
/// and a move of a lamp that is not there, and undoes each step. A level's
/// kjk-only content reads back with its lamps, and an installed level's
/// lamps are left out of what its project writes. A whole model is a
/// placeable's kind of fitting, and one mesh of a room's model is not. No
/// installs.
#[test]
fn level_edit_lamps() {
    use level_edit::lamps::{read_lamps, write_lamps};
    use level_edit::lights::{read_placed, write_placed};
    use level_edit::{Edit, Editor, KjkArea, PlacedLamp, PlacedLight, Project, Target, git};

    // A lamp reads back as written.
    let lamp = PlacedLamp {
        yaw: 90.0,
        pitch: -45.0,
        roll: 12.5,
        reason: "Dark corner.".into(),
        ..PlacedLamp::new("M13AA_01A", "m13aa_01a_lamp2", [1.5, -2.0, 4.2])
    };
    let text = write_lamps("", "k1", "danm13", std::slice::from_ref(&lamp)).unwrap();
    assert_eq!(read_lamps(&text, "k1", "danm13").unwrap(), vec![lamp]);
    assert!(read_lamps(&text, "tsl", "danm13").unwrap().is_empty());
    assert!(text.contains("model = \"m13aa_01a\""));
    assert!(text.contains("on = \"room\""));
    assert!(text.contains("pitch = -45"));
    let flat = write_lamps(
        "",
        "k1",
        "danm13",
        &[PlacedLamp::new("plc_lamp", "", [0.0; 3])],
    );
    assert!(
        !flat.unwrap().contains("pitch"),
        "a lamp not tipped says nothing of it"
    );

    // The lamps and the lights of an area keep each other.
    let light = PlacedLight {
        at: [1.0, 2.0, 3.0],
        ..Default::default()
    };
    let lamp = PlacedLamp::new("plc_lamp", "", [0.0; 3]);
    let text = "# Lights.\n\n[rules]\nstrong = 1.1\n";
    let text = write_placed(text, "k1", "danm13", std::slice::from_ref(&light)).unwrap();
    let text = write_lamps(&text, "k1", "danm13", std::slice::from_ref(&lamp)).unwrap();
    assert_eq!(read_placed(&text, "k1", "danm13").unwrap(), vec![light]);
    assert_eq!(read_lamps(&text, "k1", "danm13").unwrap(), vec![lamp]);
    assert!(text.starts_with("# Lights.\n\n[rules]\nstrong = 1.1\n"));
    // Taking the lamps away leaves the light.
    let text = write_lamps(&text, "k1", "danm13", &[]).unwrap();
    assert!(!text.contains("[[lamp]]"));
    assert!(text.contains("[[placed]]"));

    // Lamps are placed, moved, turned, copied and deleted, with undo.
    let mut editor = Editor::new(Project::new(
        &std::env::temp_dir().join("kjk-lamps"),
        "k1",
        "danm13",
        "m13aa",
        git::empty(),
    ));
    let lamp = PlacedLamp::new("m13aa_01a", "lamp2", [4.0, 5.0, 2.5]);
    editor.apply(Edit::AddLamp(lamp.clone())).unwrap();
    assert_eq!(editor.selected, Some(Target::Lamp(0)));
    editor
        .apply(Edit::Move(Target::Lamp(0), [1.0, 1.0, 2.0]))
        .unwrap();
    editor.apply(Edit::Turn(Target::Lamp(0), 450.0)).unwrap();
    assert_eq!(
        editor.placement(Target::Lamp(0)),
        Some(([1.0, 1.0, 2.0], 90.0))
    );
    editor.apply(Edit::Duplicate(Target::Lamp(0))).unwrap();
    assert_eq!(editor.project.kjk.lamps.len(), 2);
    let mut kept = editor.project.kjk.lamps[1].clone();
    kept.reason = "The hall's far end was dark.".into();
    editor.apply(Edit::SetLamp(1, kept)).unwrap();
    editor.apply(Edit::Delete(Target::Lamp(0))).unwrap();
    assert_eq!(
        editor.project.kjk.lamps[0].reason,
        "The hall's far end was dark."
    );
    assert!(
        editor
            .apply(Edit::AddLamp(PlacedLamp::new("", "", [0.0; 3])))
            .is_err()
    );
    assert!(editor.apply(Edit::Move(Target::Lamp(5), [0.0; 3])).is_err());
    // The delete, the change, the copy, the turn and the move undone.
    for _ in 0..5 {
        assert!(editor.undo());
    }
    assert_eq!(editor.project.kjk.lamps, vec![lamp.clone()]);

    // A level's kjk-only content reads back with its lamps. An installed
    // level's lamps are left out of what its project writes.
    let area = KjkArea {
        lamps: vec![lamp],
        ..KjkArea::default()
    };
    assert_eq!(KjkArea::parse(&area.write()).unwrap(), area);
    let mut installed = editor.project.clone();
    installed.kjk = area;
    assert!(installed.own_kjk().lamps.is_empty());

    // A whole model is a placeable's kind.
    assert!(PlacedLamp::new("plc_lamp", "", [0.0; 3]).on_placeable);
    assert!(!PlacedLamp::new("m01aa_01a", "lamp", [0.0; 3]).on_placeable);
}

/// The waypoints that are places a character is put
/// (`level_edit::git::is_post`, proposed 2026-11-23, awaiting approval;
/// moved here from the level editor's own unit tests). The level editor
/// marks such a waypoint with its own icon. A waypoint is one when a word
/// of its tag, between `_`s and with its trailing digits left off, is a
/// party member's name, `pc`, `party` or `post`, in capitals or not. A
/// word that only begins with such a name is none. No installs.
#[test]
fn level_edit_posts() {
    use level_edit::git::is_post;

    for tag in [
        "dan13_wp_carth_halk",
        "POST_dan13_zzshari",
        "K_MESSENGER_SPAWN_PC0",
        "wp_hk47_01",
    ] {
        assert!(is_post(tag), "{tag} is a post");
    }
    for tag in ["wp_dan13_jedim_01", "wp_hkfoo"] {
        assert!(!is_post(tag), "{tag} is no post");
    }
}

/// A project exported as a mod into one folder again and again
/// (`level_edit::mods::export`, `docs/LEVEL-EDIT.md`, "Sharing a level";
/// proposed 2026-11-23, awaiting approval), on a project the test makes of
/// one placeable, one collision box and one compiled script. The first
/// export writes the level's object list, the script, the level's kjk-only
/// content, the mod's list of its files and the readme. Two files of the
/// person's own are then put into the export's folder, and the project's
/// script is replaced by another. The second export takes the old script
/// out, brings the new one, leaves the person's two files as they are and
/// says that 2 files were left. The mod's list names neither of them. A
/// third export leaves them again, so the list never took them for the
/// mod's own. A folder that holds a file and no export is refused, and its
/// file stays. No installs.
#[test]
fn level_edit_mod_export() {
    use level_edit::{BoxRole, CollisionBox, Edit, Editor, Kind, Project, git, mods};

    let root = std::env::temp_dir().join(format!("kjk-mod-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (folder, to) = (root.join("project"), root.join("export"));
    let mut start = git::empty();
    git::add(
        &mut start,
        Kind::Placeable,
        "plc_footlker",
        [3.0, 4.0, 0.0],
        0.0,
    );
    let mut editor = Editor::new(Project::new(&folder, "k1", "ebo_m12aa", "m12aa", start));
    editor
        .apply(Edit::AddBox(CollisionBox {
            name: "ledge".into(),
            centre: [4.0, 4.0, 2.0],
            size: [2.0, 1.0, 0.3],
            yaw: 30.0,
            role: BoxRole::Solid,
        }))
        .unwrap();
    editor.project.save("kjk test").unwrap();
    std::fs::write(folder.join("kje_door.ncs"), b"the door's script").unwrap();

    let exported = mods::export(&editor.project, &to, &[]).unwrap();
    assert_eq!(exported.left, 0);
    let list = "override/kjk-mod-project.toml";
    for inside in [
        "override/m12aa.git",
        "override/kje_door.ncs",
        "override/kjk-area-m12aa.toml",
        list,
        mods::README,
    ] {
        assert!(to.join(inside).is_file(), "the export has {inside}");
    }
    let listed = std::fs::read_to_string(to.join(list)).unwrap();
    assert!(listed.contains("override/kje_door.ncs"));

    // The person's own files, and the project's script replaced.
    std::fs::write(to.join("notes.txt"), "mine").unwrap();
    std::fs::write(to.join("override").join("mine.txt"), "mine").unwrap();
    std::fs::remove_file(folder.join("kje_door.ncs")).unwrap();
    std::fs::write(folder.join("kje_gate.ncs"), b"the gate's script").unwrap();
    let exported = mods::export(&editor.project, &to, &[]).unwrap();
    assert_eq!(exported.left, 2);
    assert!(!to.join("override/kje_door.ncs").exists());
    assert!(to.join("override/kje_gate.ncs").is_file());
    let mine = |inside: &str| std::fs::read_to_string(to.join(inside)).ok();
    assert_eq!(mine("notes.txt").as_deref(), Some("mine"));
    assert_eq!(mine("override/mine.txt").as_deref(), Some("mine"));
    let listed = std::fs::read_to_string(to.join(list)).unwrap();
    assert!(listed.contains("override/kje_gate.ncs"));
    assert!(!listed.contains("kje_door"));
    assert!(!listed.contains("mine.txt") && !listed.contains("notes.txt"));

    // Exported again, they are left again.
    let exported = mods::export(&editor.project, &to, &[]).unwrap();
    assert_eq!(exported.left, 2);
    assert_eq!(mine("notes.txt").as_deref(), Some("mine"));
    assert_eq!(mine("override/mine.txt").as_deref(), Some("mine"));

    // A folder that holds a file and no export is refused.
    let other = root.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("keep.txt"), "kept").unwrap();
    assert!(mods::export(&editor.project, &other, &[]).is_err());

    // A level with a kept bake and no other content of kjk's own: the mod
    // has the bake, and no file of the level's content.
    let lit_folder = root.join("lit");
    let lit = Project::new(&lit_folder, "k1", "tar_m02aa", "m02aa", git::empty());
    lit.save("kjk test").unwrap();
    let baked = root.join("baked");
    std::fs::create_dir_all(&baked).unwrap();
    std::fs::write(baked.join("lm0.png"), b"png").unwrap();
    assert_eq!(
        level_edit::lighting::keep_bake(&lit_folder, "tar_m02aa", &baked),
        Ok(1)
    );
    let lit_to = root.join("lit-mod");
    mods::export(&lit, &lit_to, &[]).unwrap();
    assert!(
        lit_to.join("override/kjk-bake/tar_m02aa/lm0.png").is_file(),
        "the bake of a level with no other content of kjk's own"
    );
    assert!(!lit_to.join("override/kjk-area-m02aa.toml").exists());

    // Read as installed mods. Two mods that bring kjk's content for one
    // level are named, and the first one read is the level's.
    let installed = root.join("installed");
    std::fs::create_dir_all(&installed).unwrap();
    let area_of = |file: &str, named: &str| {
        let mut kjk = level_edit::KjkArea::default();
        kjk.boxes.push(CollisionBox {
            name: named.into(),
            centre: [1.0, 1.0, 1.0],
            size: [1.0, 1.0, 1.0],
            yaw: 0.0,
            role: BoxRole::Solid,
        });
        let path = installed.join(file);
        let text = format!(
            "module = \"tar_m02aa\"\narea = \"m02aa\"\n\n{}",
            kjk.write()
        );
        std::fs::write(&path, text).unwrap();
        (file.to_string(), path)
    };
    let files = vec![
        area_of("kjk-area-m02aa.toml", "first"),
        area_of("kjk-area-m02aa_b.toml", "second"),
    ];
    let found = mods::read(&files);
    assert_eq!(found.levels.len(), 2, "{:?}", found.notes);
    assert!(
        (found.notes.iter())
            .any(|note| note.contains("two mods bring kjk's content for the level tar_m02aa")),
        "{:?}",
        found.notes
    );
    let played = Project::of_mods(&installed, "k1", found.levels);
    assert_eq!(played.kjk.boxes[0].name, "first");
    assert!(played.parked.is_empty(), "{:?}", played.parked.keys());

    // A mod's own module file, a new map's, is told when it is missing and
    // when it is not the file the mod brought.
    let yard = mods::Manifest {
        name: "yard".into(),
        version: "1".into(),
        files: vec![("modules/kje_yard.mod".into(), 4, String::new())],
        ..mods::Manifest::default()
    };
    let told = |modules: &[(String, std::path::PathBuf)], what: &str| {
        let notes = mods::module_notes(std::slice::from_ref(&yard), modules);
        (notes.iter()).any(|note| note.contains(what) && note.contains("modules/kje_yard.mod"))
    };
    assert!(told(&[], "are missing"));
    let another = installed.join("kje_yard.mod");
    std::fs::write(&another, b"another map").unwrap();
    assert!(told(
        &[("kje_yard.mod".into(), another)],
        "were overwritten"
    ));
    assert_eq!(
        std::fs::read_to_string(other.join("keep.txt"))
            .ok()
            .as_deref(),
        Some("kept")
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// The kjk mods found at the start in a large `override/` folder
/// (`level_edit::active::override_files`, proposed 2026-12-10, awaiting
/// approval), in a folder the test makes. The folder holds 5,000 textures
/// at its top and 200 folders of 10 files each, as a texture pack has
/// them. An exported mod with a kept bake, a collision box and a script is
/// copied into it, and the mod was built on a file one folder down. The
/// listing holds the bake's lightmap, the mod's manifest, every file the
/// manifest lists, and the file it was built on. It holds no file of the
/// texture pack's folders. Read from the listing, the mod gives the same
/// levels, bakes and manifest as it gives read from every file of its
/// export, with no notes. Without the kjk files, the listing is empty. The
/// test prints how long the listing took, and does not check it. No
/// installs.
#[test]
fn kjk_mods_found_in_a_large_override() {
    use level_edit::{BoxRole, CollisionBox, Edit, Editor, Project, git, mods};
    use std::path::{Path, PathBuf};

    // Every file under `folder`, by its lowercase path inside it.
    fn every_file(folder: &Path, inside: &str, files: &mut Vec<(String, PathBuf)>) {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let inside = if inside.is_empty() {
                name
            } else {
                format!("{inside}/{name}")
            };
            if entry.path().is_dir() {
                every_file(&entry.path(), &inside, files);
            } else {
                files.push((inside, entry.path()));
            }
        }
    }

    let root = std::env::temp_dir().join(format!("kjk-large-override-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = root.join("project");
    let mut editor = Editor::new(Project::new(
        &folder,
        "k1",
        "tar_m02aa",
        "m02aa",
        git::empty(),
    ));
    editor
        .apply(Edit::AddBox(CollisionBox {
            name: "ledge".into(),
            centre: [4.0, 4.0, 2.0],
            size: [2.0, 1.0, 0.3],
            yaw: 30.0,
            role: BoxRole::Solid,
        }))
        .unwrap();
    editor.project.save("kjk test").unwrap();
    std::fs::write(folder.join("kje_door.ncs"), b"the door's script").unwrap();
    let baked = root.join("baked");
    std::fs::create_dir_all(&baked).unwrap();
    std::fs::write(baked.join("lm0.png"), b"png").unwrap();
    level_edit::lighting::keep_bake(&folder, "tar_m02aa", &baked).unwrap();
    // The file of another mod that this one was built on.
    let patched = root.join("k_patched.utc");
    std::fs::write(&patched, b"a patched creature").unwrap();
    let built_on = "override/patch/k_patched.utc";
    let exported = root.join("export");
    let needs = [(built_on.to_string(), patched.clone())];
    mods::export(&editor.project, &exported, &needs).unwrap();
    let mut mod_files = Vec::new();
    every_file(&exported.join("override"), "", &mut mod_files);
    mod_files.sort();

    // The texture pack, then the mod and the file it was built on.
    let overrides = root.join("installed").join("Override");
    std::fs::create_dir_all(&overrides).unwrap();
    for n in 0..5_000 {
        std::fs::write(overrides.join(format!("tex_{n:05}.tga")), b"").unwrap();
    }
    for n in 0..200 {
        let pack = overrides.join(format!("pack_{n:03}"));
        std::fs::create_dir_all(&pack).unwrap();
        for m in 0..10 {
            std::fs::write(pack.join(format!("tex_{m}.tga")), b"").unwrap();
        }
    }
    for (inside, from) in &mod_files {
        let to = overrides.join(inside);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(from, to).unwrap();
    }
    std::fs::create_dir_all(overrides.join("Patch")).unwrap();
    std::fs::copy(&patched, overrides.join("Patch").join("k_patched.utc")).unwrap();

    let started = std::time::Instant::now();
    let files = level_edit::active::override_files(&overrides);
    eprintln!(
        "listed {} files of the override folder in {:.1} ms",
        files.len(),
        started.elapsed().as_secs_f64() * 1000.0
    );
    let listed = |inside: &str| files.iter().any(|(had, _)| had == inside);
    assert!(listed("kjk-bake/tar_m02aa/lm0.png"));
    assert!(listed("kjk-mod-project.toml"));
    assert!(listed("patch/k_patched.utc"));
    assert!(!files.iter().any(|(had, _)| had.starts_with("pack_")));
    let mut sorted = files.clone();
    sorted.sort();
    assert_eq!(files, sorted, "the listing is sorted");

    let found = mods::read(&files);
    assert_eq!(found.notes, Vec::<String>::new());
    assert_eq!(found.mods.len(), 1);
    for (path, ..) in &found.mods[0].files {
        let inside = path.strip_prefix("override/").unwrap_or(path);
        assert!(
            path.starts_with("modules/") || listed(inside),
            "the listing has {path}"
        );
    }
    assert_eq!(
        mods::needs_notes(&found.mods, &files, &[]),
        Vec::<String>::new()
    );
    let whole = mods::read(&mod_files);
    let modules = |found: &mods::Found| -> Vec<String> {
        (found.levels.iter())
            .map(|(module, ..)| module.clone())
            .collect()
    };
    assert_eq!(modules(&found), modules(&whole));
    assert_eq!(modules(&found), ["tar_m02aa"]);
    assert_eq!(
        found.bakes.keys().collect::<Vec<_>>(),
        whole.bakes.keys().collect::<Vec<_>>()
    );
    assert_eq!(found.mods, whole.mods);
    assert_eq!(found.world, whole.world);

    // Without the kjk files, no kjk mod is installed.
    for (inside, _) in &files {
        if inside.starts_with("kjk-") && !inside.contains('/') {
            std::fs::remove_file(overrides.join(inside)).unwrap();
        }
    }
    std::fs::remove_dir_all(overrides.join("kjk-bake")).unwrap();
    assert_eq!(
        level_edit::active::override_files(&overrides),
        Vec::<(String, PathBuf)>::new()
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// What two machines that play a level editor project together compare
/// (`level_edit::active::with_scripts`, `docs/LEVEL-EDIT.md`; proposed
/// 2026-11-23, awaiting approval), in a folder the test makes. The
/// project's digest is mixed with its compiled scripts, each `NAME.ncs` at
/// the top of its folder. A compiled script added, a compiled script
/// changed and another project's digest each give another value. A
/// script's source, its debug notes and any other file of the folder give
/// the same value. No installs.
#[test]
fn level_edit_compared_scripts() {
    use level_edit::active::with_scripts;

    let folder = std::env::temp_dir().join(format!("kjk-compared-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let write = |name: &str, bytes: &[u8]| std::fs::write(folder.join(name), bytes).unwrap();
    let digest = [7u8; 32];
    let none = with_scripts(&digest, &folder);
    assert_eq!(with_scripts(&digest, &folder), none);

    write("kje_a.ncs", b"one");
    let one = with_scripts(&digest, &folder);
    assert_ne!(one, none, "a compiled script is compared");
    write("kje_a.nss", b"void main() {}");
    write("kje_a.ndb", b"notes");
    write("m12aa.git", b"objects");
    assert_eq!(
        with_scripts(&digest, &folder),
        one,
        "a source, debug notes and other files are not"
    );
    write("kje_a.ncs", b"two");
    let two = with_scripts(&digest, &folder);
    assert_ne!(two, one, "a changed script is told");
    write("kje_b.ncs", b"two");
    assert_ne!(
        with_scripts(&digest, &folder),
        two,
        "a further script is told"
    );
    assert_ne!(
        with_scripts(&[8u8; 32], &folder),
        with_scripts(&digest, &folder),
        "another project's digest is told"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// A lamp placed by hand that is one mesh of a room's model
/// (`kjk_game::lamps::light_mesh`; proposed 2026-11-23, awaiting approval;
/// moved here from the game's own unit test), on a model the test makes of
/// a floor and a lamp's mesh. The lamp is its one mesh, about its own
/// middle, at the model's root. It is lit at runtime, glows, and casts no
/// shadow. A node the model does not have is refused, and so is a node
/// that has no mesh. The game is built only with `--features rig`.
#[cfg(feature = "rig")]
#[test]
fn lamp_light_mesh() {
    use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
    use kjk_game::lamps::light_mesh;

    let node = |name: &str, translation: [f32; 3]| {
        let mut world = IDENTITY;
        // The translation is in the last column's rows.
        world[0][3] = translation[0];
        world[1][3] = translation[1];
        world[2][3] = translation[2];
        NodeIr {
            name: name.into(),
            parent: Some(0),
            translation,
            rotation: [0.0, 0.0, 0.0, 1.0],
            world,
            animated: false,
        }
    };
    let mesh = |node: usize, positions: Vec<[f32; 3]>| MeshIr {
        node,
        normals: vec![[0.0, 0.0, -1.0]; positions.len()],
        uv1: Vec::new(),
        uv2: vec![[0.0; 2]; positions.len()],
        indices: vec![0, 1, 2],
        texture: Some("lts_panel".into()),
        lightmap: Some("room_lm0".into()),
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
        positions,
    };
    let room = ModelIr {
        name: "m01aa_01a".into(),
        supermodel: None,
        nodes: vec![
            node("m01aa_01a", [0.0; 3]),
            node("floor", [0.0; 3]),
            node("lamp", [10.0, 0.0, 3.0]),
        ],
        meshes: vec![
            mesh(1, vec![[0.0; 3], [5.0, 0.0, 0.0], [0.0, 5.0, 0.0]]),
            mesh(2, vec![[-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.5, 0.0]]),
        ],
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
    };
    let lamp = light_mesh(room.clone(), "LAMP").unwrap();
    assert_eq!(lamp.meshes.len(), 1);
    let mesh = &lamp.meshes[0];
    assert_eq!(mesh.node, 0);
    assert_eq!(
        mesh.positions,
        vec![[-1.0, -0.25, 0.0], [1.0, -0.25, 0.0], [1.0, 0.25, 0.0]]
    );
    // Lit at runtime, glowing, and casting no shadow.
    assert_eq!(mesh.lightmap, None);
    assert!(mesh.uv2.is_empty());
    assert_eq!(mesh.self_illum, [1.0; 3]);
    assert!(!mesh.shadow);
    assert!(light_mesh(room.clone(), "nothing").is_err());
    assert!(light_mesh(room, "m01aa_01a").is_err());
}

/// The quest window lists the scripts that add each entry. A script adds
/// an entry when its source calls `AddJournalQuestEntry` with the tag and
/// the number written out. A call in a comment, or one that takes the tag
/// or the number from a variable, does not count. The new script the
/// window offers adds its entry and is found by the same reading.
#[test]
fn scripts_that_add_quest_entries() {
    use level_edit::journal::{added_by_source, entry_script};
    let source = r#"// kjk_hoth_beat
// While the quest is open (AddJournalQuestEntry("kjk_hoth_clear", 15) is not called here)
/* AddJournalQuestEntry("kjk_hoth_clear", 16); */
void main()
{
    string sQuest = "kjk_hoth_clear";
    AddJournalQuestEntry(sQuest, 30);
    SendMessageToPC(GetFirstPC(), "// not a comment");
    AddJournalQuestEntry( "KJK_Hoth_Clear" ,20);
    MyAddJournalQuestEntry("kjk_hoth_clear", 40);
    AddJournalQuestEntry("kje_vessk", 10, TRUE);
}
"#;
    assert_eq!(
        added_by_source(source),
        vec![
            ("kjk_hoth_clear".to_string(), 20),
            ("kje_vessk".to_string(), 10)
        ]
    );
    let made = entry_script(
        "kjk_hoth_cle_20",
        "kjk_hoth_clear",
        20,
        "No enemy\nis left.",
        true,
    );
    assert!(made.contains("// The entry reads: \"No enemy is left.\""));
    assert!(made.contains("This entry closes the quest."));
    assert_eq!(
        added_by_source(&made),
        vec![("kjk_hoth_clear".to_string(), 20)]
    );
}

/// A conversation's skill check, picked in the editor, is written as a
/// condition and, when it costs items, as a script that spends them and
/// then runs the line's own script. Each is read back from its header. A
/// Computer Use check spends computer spikes (`K_COMPUTER_SPIKE`), a Repair
/// check repair parts (`K_REPAIR_PART`), and a Security check security
/// spikes (`g_i_secspike01`). A Persuade check costs nothing.
#[test]
fn skill_checks_of_conversations() {
    use level_edit::checks::{
        self, Check, fresh_name, is_condition, read_condition, read_payment, skill,
    };
    let condition = |check: &Check| checks::condition(check).unwrap();
    let payment = |check: &Check, then: &str| checks::payment(check, then).unwrap();
    let check = Check {
        skill: "computer".into(),
        score: 6,
        cost: 2,
    };
    let made = condition(&check);
    assert!(is_condition(&made));
    assert_eq!(read_condition(&made), Some(check.clone()));
    assert!(made.contains("GetSkillRank(SKILL_COMPUTER_USE, oPC) < 6"));
    assert!(made.contains("GetItemPossessedBy(GetFirstPC(), \"K_COMPUTER_SPIKE\")"));
    assert!(made.contains("GetNumStackedItems(oItem) < 2"));
    assert_eq!(
        check.described(),
        "Requires Computer Use 6 and consumes 2 computer spikes."
    );

    let paid = payment(&check, "kjk_hoth_turrets");
    assert_eq!(
        read_payment(&paid),
        Some(("computer".into(), 2, "kjk_hoth_turrets".into()))
    );
    assert!(paid.contains("SetItemStackSize(oItem, nHave - 2);"));
    assert!(paid.contains("ExecuteScript(\"kjk_hoth_turrets\", OBJECT_SELF);"));
    let alone = payment(&check, "");
    assert_eq!(
        read_payment(&alone),
        Some(("computer".into(), 2, String::new()))
    );
    assert!(!alone.contains("ExecuteScript"));
    assert_eq!(read_condition(&paid), None);
    assert_eq!(read_payment(&made), None);

    let repair = Check {
        skill: "repair".into(),
        score: 10,
        cost: 1,
    };
    assert!(condition(&repair).contains("\"K_REPAIR_PART\""));
    assert_eq!(
        repair.described(),
        "Requires Repair 10 and consumes 1 repair part."
    );
    assert!(
        condition(&Check {
            skill: "security".into(),
            score: 8,
            cost: 3
        })
        .contains("\"g_i_secspike01\"")
    );
    let persuade = Check {
        skill: "persuade".into(),
        score: 12,
        cost: 0,
    };
    let said = condition(&persuade);
    assert!(said.contains("SKILL_PERSUADE"));
    assert!(!said.contains("GetItemPossessedBy"));
    assert_eq!(persuade.described(), "Requires Persuade 12.");
    assert!(skill("persuade").is_some_and(|skill| skill.item.is_none()));

    assert_eq!(fresh_name(false, |name| name == "kjc_1"), "kjc_2");
    assert_eq!(fresh_name(true, |_| false), "kjp_1");
    // A script written by hand is no check.
    assert_eq!(
        read_condition("int StartingConditional() { return TRUE; }"),
        None
    );

    // No script is written of a check that is wrong: a skill no check
    // knows, a score over 99, a cost over 99. A condition used to be
    // written of the first, and it passed for every character.
    for wrong in [
        Check {
            skill: "computers".into(),
            ..check.clone()
        },
        Check {
            score: 100,
            ..check.clone()
        },
        Check {
            cost: 100,
            ..check.clone()
        },
    ] {
        assert!(checks::condition(&wrong).is_err(), "{wrong:?}");
        assert!(checks::payment(&wrong, "").is_err(), "{wrong:?}");
    }
    // The script a line runs after the cost is spent is named as a script
    // is. KOTOR 1's scripts named with `+`, `-` and `!` are taken, and a
    // name read back is the one written. A space, a quote, a line break
    // and a name of 17 characters are refused. A name with a space used to
    // be written, and the editor then no longer read the script as a
    // check's.
    for name in [
        "k_hmis_talk0+",
        "k_hmis_talk6-8",
        "k_pkor_!knexcav",
        "K_Inc_Debug",
        "a",
    ] {
        let made = payment(&check, name);
        assert_eq!(
            read_payment(&made),
            Some(("computer".into(), 2, name.to_ascii_lowercase()))
        );
    }
    for name in ["two words", "a\");b(\"", "line\nbreak", "seventeen_letters"] {
        assert!(checks::payment(&check, name).is_err(), "{name:?}");
    }
}

/// A sound object's template as the level editor plays it for its user
/// (`asset_odyssey::sound::Emitter`): its flags, its pause and its sounds
/// are read from the UTS, and its mixing group follows from whether it
/// loops and whether it is positional.
#[test]
fn sound_object_template_for_the_editor() {
    use asset_odyssey::sound::{Emitter, Group};
    use fmt_odyssey::gff::{GffField, GffStruct, GffValue};

    let field = |label: &str, value: GffValue| GffField {
        label: label.as_bytes().to_vec(),
        value,
    };
    let sound = |name: &str| GffStruct {
        id: 0,
        fields: vec![field("Sound", GffValue::ResRef(name.as_bytes().to_vec()))],
    };
    let uts = GffStruct {
        id: u32::MAX,
        fields: vec![
            field("Active", GffValue::Byte(1)),
            field("Continuous", GffValue::Byte(1)),
            field("Looping", GffValue::Byte(0)),
            field("Positional", GffValue::Byte(0)),
            field("Interval", GffValue::Dword(20000)),
            field("IntervalVrtn", GffValue::Dword(5000)),
            field("Volume", GffValue::Byte(52)),
            field(
                "Sounds",
                GffValue::List(vec![sound("as_pl_tarwal2_01"), sound("as_pl_tarwal2_02")]),
            ),
        ],
    };
    let emitter = Emitter::read(&uts);
    assert!(emitter.active && emitter.continuous && !emitter.looping);
    assert_eq!(emitter.interval_ms, 20000);
    assert_eq!(emitter.volume, 52);
    assert_eq!(emitter.sounds, ["as_pl_tarwal2_01", "as_pl_tarwal2_02"]);
    assert_eq!(emitter.group(), Group::GlobalShot);
    let looping = Emitter {
        looping: true,
        positional: true,
        ..emitter
    };
    assert_eq!(looping.group(), Group::PositionalAmbient);
}

/// GH #823: TSL's `dialogfont10x10` (used by `mipc28x6_p`'s `LBL_NAME`
/// for target character names) has no `"a"` sheet and its unsuffixed sheet
/// is 256×128 with identical placeholder boxes for all bytes 0x80..=0xFF.
/// With `SmallFonts::Small` or a window <= 1279 px wide, `GuiAssets` must
/// fall back to `dialogfont10x10b` so Cyrillic and Western names render,
/// while complete sheets (`dialogfont16x16`, `fnt_creditsa`, K1's
/// `dialogfont10x10a`) and `fnt_console` stay untouched.
#[test]
fn small_fonts_keep_non_ascii_names() {
    use ui::draw::{Sizing, SmallFonts, Textures};
    use ui::skin::Source;

    let discovery = discovery();
    if let Some(install) = discovery.get(vfs::Game::Kotor2) {
        let index = std::sync::Arc::new(vfs::DirIndex::of_install(install).expect("index opens"));
        let base = vfs::resolver::Resolver::base(
            vfs::Game::Kotor2,
            &index,
            vfs::resolver::TextureQuality::High,
        )
        .expect("base opens");
        let mut assets = ui::assets::GuiAssets::with(vfs::Game::Kotor2, index, base.clone())
            .with_skin(vfs::Game::Kotor2, base);

        for (window, small) in [
            ((1440.0, 900.0), SmallFonts::Small),
            ((1024.0, 768.0), SmallFonts::Auto),
        ] {
            assets.set_sizing(Sizing::physical(window, 1.0, 1.0, small, 1.0));
            let (id, font) = assets
                .font(Source::Skin, "dialogfont10x10")
                .expect("dialogfont10x10 loads");
            let pixels = assets.pixels(id).expect("pixels exist");
            assert!(
                font.texture == "dialogfont10x10b",
                "{small:?} at {window:?} loaded {:?}, expected dialogfont10x10b",
                font.texture
            );
            // Verify Cyrillic bytes (CP1251 "Кимтик") map to distinct non-empty cells.
            let sample: std::collections::BTreeSet<_> = [0xCAu8, 0xE8, 0xEC, 0xF2, 0xEA]
                .into_iter()
                .map(|b| {
                    let g = font.glyph(b).expect("glyph present");
                    [
                        g.uv[0].to_bits(),
                        g.uv[1].to_bits(),
                        g.uv[2].to_bits(),
                        g.uv[3].to_bits(),
                    ]
                })
                .collect();
            assert_eq!(sample.len(), 5, "distinct glyphs for Cyrillic letters");
            assert_eq!(pixels.width, 256);
            assert_eq!(pixels.height, 256);
        }

        // Complete sheets and `fnt_console` stay on their resolved sheets.
        assets.set_sizing(Sizing::physical(
            (1440.0, 900.0),
            1.0,
            1.0,
            SmallFonts::Small,
            1.0,
        ));
        let (_, big) = assets
            .font(Source::Skin, "dialogfont16x16")
            .expect("dialogfont16x16 loads");
        assert_eq!(big.texture, "dialogfont16x16");
        let (_, credits) = assets
            .font(Source::Skin, "fnt_credits")
            .expect("fnt_credits loads");
        assert_eq!(credits.texture, "fnt_creditsa");
        let (_, console) = assets
            .font(Source::Skin, "fnt_console")
            .expect("fnt_console loads");
        assert_eq!(console.texture, "fnt_console");
    } else {
        println!("tsl: no install, skipped");
    }

    if let Some(install) = discovery.get(vfs::Game::Kotor1) {
        let index = std::sync::Arc::new(vfs::DirIndex::of_install(install).expect("k1 index"));
        let base = vfs::resolver::Resolver::base(
            vfs::Game::Kotor1,
            &index,
            vfs::resolver::TextureQuality::High,
        )
        .expect("k1 base");
        let mut assets = ui::assets::GuiAssets::with(vfs::Game::Kotor1, index, base);
        assets.set_sizing(Sizing::physical(
            (1440.0, 900.0),
            1.0,
            1.0,
            SmallFonts::Small,
            1.0,
        ));
        let (_, k1_small) = assets
            .font(Source::Campaign, "dialogfont10x10")
            .expect("k1 dialogfont10x10 loads");
        assert_eq!(k1_small.texture, "dialogfont10x10a");
    } else {
        println!("k1: no install, skipped");
    }
}

/// Ported KOTOR 1 armor models whose `q_bones` (`skin.inverse_binds`) bind
/// orientation on `rfoot_g`/`lfoot_g` differs from `nodes[foot].world`:
/// `Retargeter` uses the skinned bind orientation so ankles never twist by a
/// phantom rest offset during JA poses.
#[test]
fn ported_armor_ankle_bind_rotation() {
    #[cfg(not(feature = "rig"))]
    println!("ported_armor_ankle_bind_rotation skipped: run with --features rig");
    #[cfg(feature = "rig")]
    kjk_game::cast::ported_armor_ankle_bind_probe();
}

/// JA's `_humanoid.gla` splays both legs ~15° outward in base pose while KOTOR
/// feet rest flat: un-splaying into a standing or combat pose must keep
/// `rfoot_g`/`lfoot_g` level instead of rolling boots onto their outer edges.
#[test]
fn ja_splayed_base_pose_feet_stay_level() {
    #[cfg(not(feature = "rig"))]
    println!("ja_splayed_base_pose_feet_stay_level skipped: run with --features rig");
    #[cfg(feature = "rig")]
    kjk_game::cast::ja_splayed_base_pose_feet_probe();
}

/// Modded Odyssey MDLs occasionally ship zero-length or non-finite vertex
/// normals (e.g. shoulder pads in TSL armor remodels): `ModelIr::from_model`
/// repairs degenerate normals from incident face normals while keeping valid
/// authored normals untouched.
#[test]
fn model_ir_repairs_zero_vertex_normals() {
    use asset_odyssey::model::ModelIr;
    use fmt_odyssey::mdl::{Face, Mesh, Model, Node};

    let mesh = Mesh {
        bounds: [0.0, 0.0, 0.0, 1.0, 1.0, 0.0],
        textures: ["tex".into(), "".into(), "".into(), "".into()],
        diffuse: [1.0; 3],
        ambient: [1.0; 3],
        transparency_hint: 0,
        render: true,
        shadow: false,
        lightmapped: false,
        background: false,
        beaming: false,
        rotate_texture: false,
        animate_uv: None,
        positions: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
        ],
        normals: vec![
            [0.6, 0.8, 0.0],      // valid authored normal -> keep
            [0.0, 0.0, 0.0],      // zero normal on XY face -> repair to +Z
            [f32::NAN, 0.0, 0.0], // non-finite normal on XY face -> repair to +Z
            [0.0, 0.0, 0.0],      // zero normal on degenerate face -> fallback +Z
        ],
        uv1: vec![[0.0; 2]; 4],
        uv2: Vec::new(),
        faces: vec![
            Face {
                normal: [0.0, 0.0, 1.0],
                distance: 0.0,
                material: 0,
                adjacent: [u16::MAX; 3],
                vertices: [0, 1, 2],
            },
            Face {
                normal: [0.0, 0.0, 1.0],
                distance: 0.0,
                material: 0,
                adjacent: [u16::MAX; 3],
                vertices: [3, 3, 3],
            },
        ],
        indices: vec![0, 1, 2, 3, 3, 3],
        skin: None,
        dangly: None,
        aabb: None,
        saber: false,
    };
    let root = Node {
        flags: 0,
        number: 0,
        name: "pad".into(),
        position: [0.0; 3],
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: Some(mesh),
        children: Vec::new(),
        animated: false,
    };
    let ir = ModelIr::from_model(&Model {
        name: "pad".into(),
        classification: 0,
        subclassification: 0,
        affected_by_fog: false,
        supermodel: None,
        bounding_box: [0.0; 6],
        radius: 1.0,
        animation_scale: 1.0,
        root,
        animations: Vec::new(),
    });
    let normals = &ir.meshes[0].normals;
    assert_eq!(
        normals[0],
        [0.6, 0.8, 0.0],
        "valid authored normal preserved"
    );
    assert_eq!(
        normals[1],
        [0.0, 0.0, 1.0],
        "zero normal repaired from face"
    );
    assert_eq!(normals[2], [0.0, 0.0, 1.0], "NaN normal repaired from face");
    assert_eq!(
        normals[3],
        [0.0, 0.0, 1.0],
        "degenerate-face zero normal gets unit fallback"
    );
}

/// Helper to serialize a minimal `TwoDa` table into binary 2DA V2.b bytes.
fn synthetic_twoda(columns: &[&str], rows: &[Vec<&str>]) -> Vec<u8> {
    fmt_odyssey::twoda::TwoDa {
        columns: columns.iter().map(|c| c.as_bytes().to_vec()).collect(),
        row_labels: (0..rows.len())
            .map(|i| i.to_string().into_bytes())
            .collect(),
        cells: rows
            .iter()
            .map(|row| row.iter().map(|c| c.as_bytes().to_vec()).collect())
            .collect(),
        column_separator: b'\t',
        row_separator: b'\t',
    }
    .write()
}

/// The resources of one in-memory layer, by name and type.
type SyntheticResources = std::collections::BTreeMap<(String, fmt_odyssey::ResType), Vec<u8>>;

/// Helper to build an in-memory `vfs::resolver::Resolver` for lent-table tests.
fn synthetic_odyssey_resolver(
    game: vfs::Game,
    resources: SyntheticResources,
    talk: vfs::resolver::TalkTable,
) -> vfs::resolver::Resolver {
    synthetic_layered_resolver(game, vec![(vfs::resolver::Rank::Key, resources)], talk)
}

/// An in-memory `vfs::resolver::Resolver` of `layers`, lowest first.
fn synthetic_layered_resolver(
    game: vfs::Game,
    layers: Vec<(vfs::resolver::Rank, SyntheticResources)>,
    talk: vfs::resolver::TalkTable,
) -> vfs::resolver::Resolver {
    use std::sync::Arc;
    use vfs::resolver::{Layer, Location, Resolver};
    let layer = |at: usize, rank, resources: SyntheticResources| {
        let map = (resources.into_iter())
            .map(|((name, restype), bytes)| {
                let held: Arc<[u8]> = bytes.into();
                let location = Location {
                    path: std::path::PathBuf::from(format!("synthetic/{name}.{}", restype.0)),
                    offset: 0,
                    size: held.len() as u64,
                    held: Some(held),
                };
                ((name, restype), location)
            })
            .collect();
        let name = if at == 0 {
            "synthetic".into()
        } else {
            format!("synthetic{at}")
        };
        Arc::new(Layer {
            name,
            rank,
            resources: map,
            hidden: Default::default(),
        })
    };
    Resolver {
        game,
        layers: (layers.into_iter().enumerate())
            .map(|(at, (rank, resources))| layer(at, rank, resources))
            .collect(),
        streams: Vec::new(),
        problems: Vec::new(),
        talk,
        lent: None,
        rows: Arc::default(),
        overlay_dirs: Vec::new(),
        power_shapes: Arc::default(),
        saber_styles: Arc::default(),
    }
}

/// Helper to serialize a minimal `TLK V3.0` file on disk for talk-table tests.
fn write_synthetic_tlk(path: &std::path::Path, entries: &[&str]) {
    let mut out = Vec::new();
    out.extend_from_slice(b"TLK V3.0");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    let string_offset = (20 + 40 * entries.len()) as u32;
    out.extend_from_slice(&string_offset.to_le_bytes());
    let mut strings = Vec::new();
    for text in entries {
        let mut entry = [0u8; 40];
        let offset = strings.len() as u32;
        let len = text.len() as u32;
        entry[0..4].copy_from_slice(&fmt_odyssey::tlk::TEXT_PRESENT.to_le_bytes());
        entry[28..32].copy_from_slice(&offset.to_le_bytes());
        entry[32..36].copy_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&entry);
        strings.extend_from_slice(text.as_bytes());
    }
    out.extend_from_slice(&strings);
    std::fs::write(path, out).expect("write synthetic tlk");
}

/// KOTOR 1 mods adding `effecticon.2da` rows at `>= 76` keep their own icons
/// intact; lent KOTOR 2 icons append after K1's mod rows and lent scripts
/// transparently remap canonical `>= 76` icon IDs via `Library::with_lent_icons`,
/// leaving K1 mod scripts untouched.
#[test]
fn lent_effect_icons_preserve_k1_mod_rows_and_remap() {
    use fmt_odyssey::ResType;
    use fmt_odyssey::ncs::{Const, Op};
    use script_ncs::probes::Asm;
    use sim::combat::effects::Modifies;
    use std::collections::BTreeMap;

    let catalog_src = "\
effect EffectBlind();
effect SetEffectIcon(effect eEffect, int nIcon);
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration = 0.0f);
object GetFirstPC();
";
    let mut asm = Asm::default();
    // ApplyEffectToObject(1 /* TEMP */, SetEffectIcon(EffectBlind(), 76), GetFirstPC(), 5.0)
    asm.op(Op::Const(Const::Float(5.0)))
        .op(Op::Action {
            routine: 3,
            args: 0,
        })
        .op(Op::Const(Const::Int(76)))
        .op(Op::Action {
            routine: 0,
            args: 0,
        })
        .op(Op::Action {
            routine: 1,
            args: 2,
        })
        .op(Op::Const(Const::Int(1)))
        .op(Op::Action {
            routine: 2,
            args: 4,
        })
        .op(Op::Retn);
    let ncs = asm.build();
    let ncs_bytes = ncs.write();

    let spell_cols = [
        "label",
        "usertype",
        "name",
        "guardian",
        "consular",
        "sentinel",
        "impactscript",
        "prerequisites",
    ];
    let k1_rows = usize::from(rules::rows::Table::Spells.kotor1_rows());
    let base_spell_rows: Vec<Vec<&str>> = (0..k1_rows)
        .map(|i| {
            let label: &'static str = Box::leak(format!("BASE_SP_{i}").into_boxed_str());
            vec![label, "0", "0", "255", "255", "255", "****", "****"]
        })
        .collect();
    let mut tsl_spell_rows = base_spell_rows.clone();
    tsl_spell_rows.push(vec![
        "FORCE_POWER_LENT_ICON_TEST",
        "1",
        "1",
        "1",
        "255",
        "255",
        "k_sp2_icontest",
        "****",
    ]);

    let icon_cols = ["label", "iconresref"];
    let vanilla_icons: Vec<Vec<&str>> = (0..76)
        .map(|i| {
            let label: &'static str = Box::leak(format!("ICON_{i}").into_boxed_str());
            vec![label, "****"]
        })
        .collect();
    let mut k1_icons = vanilla_icons.clone();
    k1_icons.extend([
        vec!["MOD_ICON_76", "ip_mod_76"],
        vec!["MOD_ICON_77", "ip_mod_77"],
        vec!["MOD_ICON_78", "ip_mod_78"],
    ]);
    let mut tsl_icons = vanilla_icons;
    tsl_icons.extend([
        vec!["TSL_ICON_76", "ip_tsl_76"],
        vec!["TSL_ICON_77", "ip_tsl_77"],
        vec!["TSL_ICON_78", "ip_tsl_78"],
    ]);

    let mut k1_res = BTreeMap::new();
    k1_res.insert(
        ("nwscript".into(), ResType::NSS),
        catalog_src.as_bytes().to_vec(),
    );
    k1_res.insert(
        ("spells".into(), ResType::TWO_DA),
        synthetic_twoda(&spell_cols, &base_spell_rows),
    );
    k1_res.insert(
        ("effecticon".into(), ResType::TWO_DA),
        synthetic_twoda(&icon_cols, &k1_icons),
    );

    let mut tsl_res = BTreeMap::new();
    tsl_res.insert(
        ("nwscript".into(), ResType::NSS),
        catalog_src.as_bytes().to_vec(),
    );
    tsl_res.insert(
        ("spells".into(), ResType::TWO_DA),
        synthetic_twoda(&spell_cols, &tsl_spell_rows),
    );
    tsl_res.insert(
        ("effecticon".into(), ResType::TWO_DA),
        synthetic_twoda(&icon_cols, &tsl_icons),
    );
    tsl_res.insert(("k_sp2_icontest".into(), ResType::NCS), ncs_bytes.clone());

    let mut k1 = synthetic_odyssey_resolver(vfs::Game::Kotor1, k1_res, Default::default());
    let tsl = synthetic_odyssey_resolver(vfs::Game::Kotor2, tsl_res, Default::default());
    let lent = k1.lend(&tsl).expect("k1.lend");
    let parsed = k1.two_da("effecticon").expect("effecticon");
    assert_eq!(parsed.cells.len(), 82);
    assert_eq!(
        parsed.resref(76, "iconresref").as_deref(),
        Some("ip_mod_76")
    );
    assert_eq!(
        parsed.resref(77, "iconresref").as_deref(),
        Some("ip_mod_77")
    );
    assert_eq!(
        parsed.resref(78, "iconresref").as_deref(),
        Some("ip_mod_78")
    );
    assert_eq!(
        parsed.resref(79, "iconresref").as_deref(),
        Some("ip_tsl_76")
    );
    assert_eq!(
        parsed.resref(80, "iconresref").as_deref(),
        Some("ip_tsl_77")
    );
    assert_eq!(
        parsed.resref(81, "iconresref").as_deref(),
        Some("ip_tsl_78")
    );

    let icon_map = lent.icon_map();
    assert_eq!(icon_map.get(&76), Some(&79));
    assert_eq!(icon_map.get(&77), Some(&80));
    assert_eq!(icon_map.get(&78), Some(&81));
    assert!(!icon_map.contains_key(&75));

    // Verify simulation runtime remaps lent script icon 76 -> 79 while
    // leaving a K1 mod script's icon 76 untouched.
    let mut scripts = BTreeMap::new();
    scripts.insert("k2_sp2_icontest".to_string(), ncs.clone());
    scripts.insert("k_mod_icontest".to_string(), ncs);
    let canonical = ["k2_sp2_icontest".to_string()].into_iter().collect();
    let catalog = script_ncs::Catalog::parse(catalog_src).expect("catalog");
    let library = sim::script::Library::new(catalog, scripts, sim::script::Talents::default())
        .with_lent_icons(icon_map, canonical);
    let level = sim::determinism::proving_ground().with_scripts(library);
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), level).expect("sim world");
    let mut tick = 0u64;
    let mut step_once = |world: &mut sim::SimWorld| {
        tick += 1;
        sim::step(
            world,
            tick,
            &sim::TickInput::default(),
            100,
            sim::StepReason::Authority,
        )
    };
    let mut state = world.script_state().clone();
    state.pending.push(sim::script::Pending::new(
        "k2_sp2_icontest",
        sim::script::MODULE,
    ));
    world.set_script_state(state);
    step_once(&mut world);
    let snap = step_once(&mut world);
    let pc_icons: Vec<u16> = snap
        .body(sim::Seat(0))
        .and_then(|e| e.fighter)
        .map(|f| f.effects.icons(snap.time_ms).collect())
        .unwrap_or_else(Vec::new);
    assert!(
        pc_icons.contains(&79) && !pc_icons.contains(&76),
        "lent script must remap icon 76 -> 79, got {pc_icons:?}"
    );

    let mut state = world.script_state().clone();
    state.pending.push(sim::script::Pending::new(
        "k_mod_icontest",
        sim::script::MODULE,
    ));
    world.set_script_state(state);
    step_once(&mut world);
    let snap2 = step_once(&mut world);
    let mod_icons: Vec<i16> = snap2
        .body(sim::Seat(0))
        .and_then(|e| e.fighter)
        .map(|f| {
            f.effects
                .lasting
                .iter()
                .flatten()
                .filter(|l| l.modifies == Modifies::Icon)
                .map(|l| l.amount)
                .collect()
        })
        .unwrap_or_else(Vec::new);
    assert!(
        mod_icons.contains(&76),
        "K1 mod script must keep icon 76, got {mod_icons:?}"
    );
}

/// When a KOTOR 1 mod (`K2 Force Powers for K1`) gives two rows the label
/// `FORCE_POWER_IMPROVED_FORCE_BARRIER` where the second is named
/// `"Master Force Barrier"`, lending KOTOR 2 powers skips
/// `FORCE_POWER_MASTER_FORCE_BARRIER` by normalized display name and relinks
/// prerequisites referencing it to K1's mod row.
#[test]
fn lent_powers_deduplicate_master_force_barrier_by_display_name() {
    use fmt_odyssey::ResType;
    use fmt_odyssey::ncs::Op;
    use script_ncs::probes::Asm;
    use std::collections::BTreeMap;

    let stamp = std::process::id();
    let k1_tlk = std::env::temp_dir().join(format!("kjk_test_k1_{stamp}.tlk"));
    let tsl_tlk = std::env::temp_dir().join(format!("kjk_test_tsl_{stamp}.tlk"));
    write_synthetic_tlk(
        &k1_tlk,
        &[
            "",
            "Force Strike",
            "Improved Force Barrier",
            "Master Force Barrier",
        ],
    );
    write_synthetic_tlk(
        &tsl_tlk,
        &[
            "",
            "Force Strike",
            "Improved Force Barrier",
            "  Master   Force Barrier ",
            "Barrier Followup",
        ],
    );

    let catalog_src = "void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration = 0.0f);\n";
    let mut asm = Asm::default();
    asm.op(Op::Retn);
    let empty_ncs = asm.build().write();

    let spell_cols = [
        "label",
        "usertype",
        "name",
        "guardian",
        "consular",
        "sentinel",
        "impactscript",
        "prerequisites",
    ];
    let k1_rows = usize::from(rules::rows::Table::Spells.kotor1_rows());
    let mut k1_spell_rows: Vec<Vec<String>> = (0..k1_rows)
        .map(|i| {
            vec![
                format!("BASE_SP_{i}"),
                "0".into(),
                "0".into(),
                "255".into(),
                "255".into(),
                "255".into(),
                "****".into(),
                "****".into(),
            ]
        })
        .collect();
    let mut tsl_spell_rows = k1_spell_rows.clone();
    // K1 mod adds two rows both labelled FORCE_POWER_IMPROVED_FORCE_BARRIER
    k1_spell_rows.push(vec![
        "FORCE_POWER_IMPROVED_FORCE_BARRIER".into(),
        "1".into(),
        "2".into(),
        "1".into(),
        "255".into(),
        "255".into(),
        "k_mod_barrier".into(),
        "****".into(),
    ]);
    let k1_master_row = k1_rows + 1;
    k1_spell_rows.push(vec![
        "FORCE_POWER_IMPROVED_FORCE_BARRIER".into(),
        "1".into(),
        "3".into(),
        "1".into(),
        "255".into(),
        "255".into(),
        "k_mod_mbarrier".into(),
        "****".into(),
    ]);

    // TSL has IMPROVED, MASTER (label differs, name == "Master Force Barrier"),
    // and FOLLOWUP whose prerequisite points to TSL's MASTER row (`k1_rows + 1`).
    let tsl_master_row = k1_rows + 1;
    let prereq_str = tsl_master_row.to_string();
    tsl_spell_rows.extend([
        vec![
            "FORCE_POWER_IMPROVED_FORCE_BARRIER".into(),
            "1".into(),
            "2".into(),
            "1".into(),
            "255".into(),
            "255".into(),
            "k_sp2_impbarrier".into(),
            "****".into(),
        ],
        vec![
            "FORCE_POWER_MASTER_FORCE_BARRIER".into(),
            "1".into(),
            "3".into(),
            "1".into(),
            "255".into(),
            "255".into(),
            "k_sp2_mstbarrier".into(),
            "****".into(),
        ],
        vec![
            "FORCE_POWER_BARRIER_FOLLOWUP".into(),
            "1".into(),
            "4".into(),
            "1".into(),
            "255".into(),
            "255".into(),
            "k_sp2_followup".into(),
            prereq_str,
        ],
    ]);

    fn twoda_strings(columns: &[&str], rows: &[Vec<String>]) -> Vec<u8> {
        let refs: Vec<Vec<&str>> = rows
            .iter()
            .map(|r| r.iter().map(String::as_str).collect())
            .collect();
        synthetic_twoda(columns, &refs)
    }
    let mut k1_res = BTreeMap::new();
    k1_res.insert(
        ("nwscript".into(), ResType::NSS),
        catalog_src.as_bytes().to_vec(),
    );
    k1_res.insert(
        ("spells".into(), ResType::TWO_DA),
        twoda_strings(&spell_cols, &k1_spell_rows),
    );
    let mut tsl_res = BTreeMap::new();
    tsl_res.insert(
        ("nwscript".into(), ResType::NSS),
        catalog_src.as_bytes().to_vec(),
    );
    tsl_res.insert(
        ("spells".into(), ResType::TWO_DA),
        twoda_strings(&spell_cols, &tsl_spell_rows),
    );
    for script in ["k_sp2_impbarrier", "k_sp2_mstbarrier", "k_sp2_followup"] {
        tsl_res.insert((script.into(), ResType::NCS), empty_ncs.clone());
    }

    let k1 = synthetic_odyssey_resolver(
        vfs::Game::Kotor1,
        k1_res,
        vfs::resolver::TalkTable::at(k1_tlk.clone()),
    );
    let tsl = synthetic_odyssey_resolver(
        vfs::Game::Kotor2,
        tsl_res,
        vfs::resolver::TalkTable::at(tsl_tlk.clone()),
    );
    let lent = vfs::lent::Lent::new(&k1, &tsl);
    let _ = std::fs::remove_file(&k1_tlk);
    let _ = std::fs::remove_file(&tsl_tlk);
    let lent = lent.expect("Lent::new");

    let labels: Vec<String> = lent
        .spells
        .values()
        .filter_map(|(_, cells)| {
            cells
                .get("label")
                .map(|b| String::from_utf8_lossy(b).into_owned())
        })
        .collect();
    assert!(
        !labels
            .iter()
            .any(|l| l == "FORCE_POWER_MASTER_FORCE_BARRIER"),
        "duplicate Master Force Barrier should not be lent; got {labels:?}"
    );
    assert_eq!(labels, vec!["FORCE_POWER_BARRIER_FOLLOWUP"]);

    let followup = lent.spells.values().next().expect("followup lent row");
    let relinked = followup
        .1
        .get("prerequisites")
        .map(|b| String::from_utf8_lossy(b).into_owned());
    assert_eq!(
        relinked.as_deref(),
        Some(k1_master_row.to_string().as_str())
    );
}

/// The loose bones of every character model of both games
/// (`asset_ja::loose`): the trees of bones that move a robe skirt, a cape,
/// a hood, a sleeve or a flap, their roots and anchors, the kind of
/// garment, the tip length of each last bone, and the links between
/// neighbouring strands. The list is read from every model of each
/// install, the module archives included, and must match `LOOSE_K1` and
/// `LOOSE_K2` word for word. Every point has finite values, every root is
/// pinned and every other point is free, and a hood is held at least 5
/// times tighter than a cape. A game that is not installed is skipped.
/// (proposed 2026-11-19)
#[test]
fn loose_bones() {
    use asset_ja::loose;
    use asset_odyssey::model::ModelIr;

    let discovery = discovery();
    for game in [vfs::Game::Kotor1, vfs::Game::Kotor2] {
        let Some(install) = discovery.get(game) else {
            println!("{}: no install, skipped", game.key());
            continue;
        };
        let index = vfs::DirIndex::of_install(install).expect("the install indexes");
        let base = vfs::resolver::Resolver::base(game, &index, vfs::resolver::TextureQuality::High)
            .expect("the install opens");
        let (rigs, flourishes) = loose_parts::rigs(&base, &index);
        let listing = loose_parts::listing(&rigs);
        println!("{} loose bones:\n{listing}", game.key());
        for name in ["pmbim", "n_darthrevan", "p_kreiabb", "n_darthnihilus"] {
            if let Some((ir, rig)) = rigs.get(name) {
                println!("{name} physics:\n{}", loose_parts::physics(ir, rig));
            }
        }
        let bodies: Vec<&(ModelIr, loose::Rig)> = rigs
            .iter()
            .filter(|(name, _)| !loose_parts::menu(name))
            .map(|(_, rig)| rig)
            .collect();
        println!(
            "{}: {} character models with loose bones, {} trees, {} points, {} links (and {} menu scenes)",
            game.key(),
            bodies.len(),
            bodies.iter().map(|(_, rig)| rig.trees.len()).sum::<usize>(),
            bodies
                .iter()
                .flat_map(|(_, rig)| &rig.trees)
                .map(|tree| tree.points.len())
                .sum::<usize>(),
            bodies.iter().map(|(_, rig)| rig.links.len()).sum::<usize>(),
            rigs.len() - bodies.len(),
        );
        for (name, (_, rig)) in &rigs {
            loose_parts::check_values(name, rig);
        }
        let flourishes: Vec<&str> = flourishes
            .iter()
            .map(String::as_str)
            .filter(|flourish| !loose_parts::menu(flourish.split(' ').next().unwrap_or("")))
            .collect();
        let expected = match game {
            vfs::Game::Kotor1 => &[][..],
            _ => &loose_parts::FLOURISHES_K2[..],
        };
        assert_eq!(
            flourishes,
            expected,
            "{}: the clips that pull a hood up or down are the only flourishes",
            game.key()
        );
        let expected = match game {
            vfs::Game::Kotor1 => loose_parts::LOOSE_K1,
            _ => loose_parts::LOOSE_K2,
        };
        let differ: Vec<String> = listing
            .lines()
            .zip(expected.lines())
            .filter(|(got, want)| got != want)
            .map(|(got, want)| format!("got {got:?}, approved {want:?}"))
            .take(10)
            .collect();
        assert!(
            differ.is_empty() && listing.lines().count() == expected.lines().count(),
            "{}: the loose bones differ from the approved list ({} lines against {}): {differ:#?}",
            game.key(),
            listing.lines().count(),
            expected.lines().count()
        );
    }
    let (hood, cape) = (
        loose::physics::defaults(loose::Kind::Hood),
        loose::physics::defaults(loose::Kind::Cape),
    );
    assert!(hood.max_distance * 5.0 <= cape.max_distance);
    assert!(hood.drive * 5.0 <= cape.drive);
    assert!(hood.bend * 5.0 <= cape.bend);
    assert!(hood.inertia * 5.0 <= cape.inertia);
}

mod loose_parts {
    use std::collections::{BTreeMap, BTreeSet, HashMap};

    use asset_ja::loose::{self, Rig};
    use asset_odyssey::model::ModelIr;
    use fmt_odyssey::ResType;
    use fmt_odyssey::mdl::Model;
    use vfs::resolver::Resolver;

    fn parse(mdl: &[u8], mdx: &[u8]) -> Option<ModelIr> {
        Model::parse(mdl, mdx)
            .ok()
            .map(|model| ModelIr::from_model(&model))
    }

    /// The MDL and MDX bytes of `name` as the game reads them. A model
    /// without an MDX reads as one with an empty MDX.
    fn bytes(base: &Resolver, name: &str) -> Option<(Vec<u8>, Vec<u8>)> {
        let mdl = base.find(name, ResType::MDL)?.location.read().ok()?;
        let mdx = base
            .find(name, ResType::MDX)
            .and_then(|found| found.location.read().ok())
            .unwrap_or_else(Vec::new);
        Some((mdl, mdx))
    }

    /// Every model's rig, with the clips of its supermodels, and the
    /// flourishes among those clips, as "model clip".
    pub fn rigs(
        base: &Resolver,
        index: &vfs::DirIndex,
    ) -> (BTreeMap<String, (ModelIr, Rig)>, BTreeSet<String>) {
        let mut models: BTreeMap<String, (Vec<u8>, Vec<u8>)> = BTreeMap::new();
        for layer in base.every_layer(index).iter() {
            for ((name, restype), location) in &layer.resources {
                let name = name.to_ascii_lowercase();
                if *restype != ResType::MDL || models.contains_key(&name) {
                    continue;
                }
                let read = bytes(base, &name).or_else(|| {
                    let mdx = layer
                        .resources
                        .get(&(name.clone(), ResType::MDX))
                        .and_then(|found| found.read().ok())
                        .unwrap_or_else(Vec::new);
                    Some((location.read().ok()?, mdx))
                });
                let Some((mdl, mdx)) = read else { continue };
                let humanoid = Model::node_names(&mdl).is_ok_and(|names| {
                    asset_ja::rig::humanoid_names(names.iter().map(String::as_str))
                });
                if humanoid {
                    models.insert(name, (mdl, mdx));
                }
            }
        }
        let mut supermodels: HashMap<String, Option<ModelIr>> = HashMap::new();
        let mut out = BTreeMap::new();
        let mut flourishes = BTreeSet::new();
        for (name, (mdl, mdx)) in models {
            let Some(ir) = parse(&mdl, &mdx) else {
                continue;
            };
            if loose::rig(&ir, &[]).trees.is_empty() {
                continue;
            }
            let mut chain = Vec::new();
            let mut next = ir.supermodel.clone();
            while let Some(up) = next.map(|n| n.to_ascii_lowercase()) {
                if up == "null" || up.is_empty() || chain.contains(&up) || chain.len() > 8 {
                    break;
                }
                let model = supermodels
                    .entry(up.clone())
                    .or_insert_with(|| bytes(base, &up).and_then(|(mdl, mdx)| parse(&mdl, &mdx)));
                next = model.as_ref().and_then(|m| m.supermodel.clone());
                chain.push(up);
            }
            let clips: Vec<_> = std::iter::once(&ir)
                .chain(chain.iter().filter_map(|up| supermodels[up].as_ref()))
                .flat_map(|model| model.animations.iter())
                .collect();
            let rig = loose::rig(&ir, &clips);
            flourishes.extend(
                (clips.iter())
                    .filter(|clip| rig.flourish(&ir, clip))
                    .map(|clip| format!("{name} {}", clip.name.to_ascii_lowercase())),
            );
            out.insert(name, (ir, rig));
        }
        (out, flourishes)
    }

    /// The flourishes of KOTOR 2, by model and clip: the clips that pull a
    /// hood up or down. `p_kreia1hstunt01` is a cutscene copy of Kreia's
    /// body that plays the same two clips.
    pub const FLOURISHES_K2: [&str; 16] = [
        "p_handmaidenbb offhood",
        "p_handmaidenbb onhood",
        "p_handmaidenbd offhood",
        "p_handmaidenbd onhood",
        "p_kreia1hbb offhood",
        "p_kreia1hbb onhood",
        "p_kreia1hstunt01 offhood",
        "p_kreia1hstunt01 onhood",
        "p_kreiabb offhood",
        "p_kreiabb onhood",
        "p_kreiaevil02 cut001w",
        "p_kreiaevil02 cut002wl",
        "p_kreiaevil02 cut003w",
        "p_kreiaevil02 cut004w",
        "p_kreiaevilbb offhood",
        "p_kreiaevilbb onhood",
    ];

    /// The main menus' scenes, which hold copies of the characters.
    pub fn menu(name: &str) -> bool {
        name == "3dgui" || name.starts_with("mainmenu")
    }

    /// Every value a finite number of at least 0 in its range, and every
    /// place finite. Each root is pinned and still, and every other point is
    /// free and comes after its parent. Each link joins two points that
    /// exist. The flat numbering and the list of bones agree with the trees.
    pub fn check_values(name: &str, rig: &Rig) {
        for tree in &rig.trees {
            for (index, point) in tree.points.iter().enumerate() {
                let p = &point.physics;
                let values = [
                    p.freedom,
                    p.max_distance,
                    p.stretch,
                    p.bend,
                    p.drive.unwrap_or(0.0),
                    p.damping,
                    p.inertia,
                    p.radius,
                    point.along,
                ];
                assert!(
                    values.iter().all(|v| v.is_finite() && *v >= 0.0)
                        && p.freedom <= 1.0
                        && p.inertia <= 1.0,
                    "{name}: a value out of its range: {point:?}"
                );
                assert!(
                    point
                        .offset
                        .iter()
                        .chain(&point.rest)
                        .all(|v| v.is_finite()),
                    "{name}: a place that is not finite: {point:?}"
                );
                match point.parent {
                    None => assert!(
                        index == 0 && p.freedom == 0.0 && p.max_distance == 0.0,
                        "{name}: a root that is not pinned"
                    ),
                    Some(parent) => assert!(
                        parent < index && p.freedom > 0.0 && p.max_distance > 0.0,
                        "{name}: a free point that is pinned, or before its parent"
                    ),
                }
            }
        }
        let points: usize = rig.trees.iter().map(|tree| tree.points.len()).sum();
        for link in &rig.links {
            for (tree, point) in [link.a, link.b] {
                assert!(
                    rig.trees.get(tree).is_some_and(|t| point < t.points.len()),
                    "{name}: a link to no point"
                );
            }
            assert!(
                rig.flat(link.a) != rig.flat(link.b) && rig.flat(link.b) < points,
                "{name}: {link:?}"
            );
        }
        let joints = rig
            .trees
            .iter()
            .flat_map(|tree| &tree.points)
            .filter(|point| !point.tip)
            .count();
        assert_eq!(rig.bones().len(), joints, "{name}: the list of bones");
    }

    pub fn listing(rigs: &BTreeMap<String, (ModelIr, Rig)>) -> String {
        rigs.iter()
            .map(|(name, (ir, rig))| format!("{name}\n{}", rig.describe(ir)))
            .collect()
    }

    /// Each point's values, one line each.
    pub fn physics(ir: &ModelIr, rig: &Rig) -> String {
        let mut text = String::new();
        for tree in &rig.trees {
            for point in &tree.points {
                let p = &point.physics;
                text += &format!(
                    "  {:<6} {:<14} {:<4} along {:.2} m, max {:.2} m, freedom {:.2}, bend {:.0e}, drive {:.0e}, damping {:.1}, inertia {:.2}, radius {:.3}\n",
                    tree.kind.name().split(' ').next().unwrap_or(""),
                    ir.nodes[point.node].name,
                    if point.tip { "tip" } else { "" },
                    point.along,
                    p.max_distance,
                    p.freedom,
                    p.bend,
                    p.drive.unwrap_or(0.0),
                    p.damping,
                    p.inertia,
                    p.radius,
                );
            }
        }
        text
    }

    /// The approved list for KOTOR 1 (`Rig::describe` of each model).
    pub const LOOSE_K1: &str = "\
3dgui
  cape from torsoupr_g: cape01_g > cape02_g > cape02_g01 > cape02_g02 > cape02_g03 (52 cm)
m40ab_c03_char01
  cape from torsoupr_g: cape01_g > cape02_g > cape02_g01 > cape02_g02 > cape02_g03 (25 cm)
m40ad_c01_char01
  cape from torsoupr_g: cape01_g > cape02_g > cape02_g01 > cape02_g02 > cape02_g03 (25 cm)
m44ac_c01_char01
  flap from lthigh_g: lflap01_g > lflap02_g > lflap03_g > lflap04_g > lflap05_g (10 cm)
  flap from rthigh_g: rflap01_g > rflap02_g > rflap03_g > rflap04_g > rflap05_g (10 cm)
  robe skirt from pelvis_g: cape01_g > cape02_g > cape03_g > cape04_g > cape05_g (10 cm)
  robe skirt from pelvis_g: bflap01_g > bflap02_g > bflap03_g > bflap04_g > bflap05_g (10 cm)
  flap from torsoupr_g: lshldr01_g > lshldr02_g > lshldr03_g (15 cm)
  flap from torsoupr_g: rshldr01_g > rshldr02_g > rshldr03_g (15 cm)
  links: near lshldr01_g~rshldr01_g x3
mainmenu
  robe skirt from pelvis_g: fflap01_g > fflap02_g > fflap03_g > fflap04_g (21 cm)
  robe skirt from pelvis_g: rflap01_g > rflap02_g > rflap03_g > rflap04_g > rflap05_g (25 cm)
  robe skirt from pelvis_g: lflap01_g > lflap02_g > lflap03_g > lflap04_g > lflap05_g (27 cm)
  cape from torsoupr_g: cape01_g > cape02_g > cape02_g01 > cape02_g02 > cape02_g03 (51 cm)
  links: near fflap01_g~lflap01_g x5, near fflap01_g~rflap01_g x5
mainmenu_model
  robe skirt from pelvis_g: fflap01_g > fflap02_g > fflap03_g > fflap04_g (22 cm)
  robe skirt from pelvis_g: rflap01_g > rflap02_g > rflap03_g > rflap04_g > rflap05_g (25 cm)
  robe skirt from pelvis_g: lflap01_g > lflap02_g > lflap03_g > lflap04_g > lflap05_g (27 cm)
  cape from torsoupr_g: cape01_g > cape02_g > cape02_g01 > cape02_g02 > cape02_g03 (52 cm)
  links: near fflap01_g~lflap01_g x5, near fflap01_g~rflap01_g x5
n_darthmalak
  robe skirt from pelvis_g: cloth_15_g > [cloth_16_g > cloth_18_g (40 cm) | cloth_26_g > cloth_27_g (40 cm)]
  robe skirt from pelvis_g: cloth_9_g > [cloth_10_g > cloth_11_g > cloth_17_g (40 cm) | cloth_20_g > cloth_21_g > cloth_22_g (43 cm)]
  robe skirt from pelvis_g: cloth_12_g > [cloth_23_g > cloth_24_g > cloth_25_g (38 cm) | cloth_13_g > cloth_14_g > cloth_19_g (35 cm)]
  cape from torsoupr_g: cloth_1_g > [cloth_2_g > cloth_4_g > cloth_6_g (60 cm) | cloth_3_g > cloth_5_g > cloth_7_g > cloth_8_g (35 cm)]
  links: branch cloth_10_g|cloth_20_g x1, branch cloth_16_g|cloth_26_g x1, branch cloth_23_g|cloth_13_g x1, branch cloth_2_g|cloth_3_g x1, root cloth_12_g x4, root cloth_15_g x3, root cloth_1_g x5, root cloth_9_g x4
n_darthmalak02
  cape from torsoupr_g: cape01_g > cape02_g > cape02_g01 > cape02_g02 > cape02_g03 (49 cm)
n_darthmalak03
  cape from torsoupr_g: cape01_g > cape02_g > cape02_g01 > cape02_g02 > cape02_g03 (49 cm)
n_darthrevan
  cape from torsoupr_g: cape01_g > cape02_g > cape03_g > cape04_g > cape05_g (41 cm)
  hood from head_g: hoodl_g (6 cm)
  hood from head_g: hood_g (11 cm)
  hood from head_g: hoodr_g (9 cm)
  flap from lshin_g: l_robe_g (14 cm)
  flap from rshin_g: r_robe_g (14 cm)
  flap from pelvis_g: belt01_g > belt02_g > belt03_g > belt04_g > belt05_g (20 cm)
  links: near hoodl_g~hood_g x1
n_darthrevanf
  cape from torsoupr_g: cape01_g > cape02_g > cape03_g > cape04_g > cape05_g (41 cm)
  flap from lshin_g: l_robe_g (14 cm)
  flap from rshin_g: r_robe_g (14 cm)
  flap from pelvis_g: belt01_g > belt02_g > belt03_g > belt04_g > belt05_g (20 cm)
n_darthrevanm
  cape from torsoupr_g: cape01_g > cape02_g > cape03_g > cape04_g > cape05_g (41 cm)
  flap from lshin_g: l_robe_g (14 cm)
  flap from rshin_g: r_robe_g (14 cm)
  flap from pelvis_g: belt01_g > belt02_g > belt03_g > belt04_g > belt05_g (20 cm)
n_mandalorian
  other from rbicep_g: rshldrplate_g (18 cm)
  other from lbicep_g: lshldrplate_g (26 cm)
p_bastilabb02
  flap from lthigh_g: lflap01_g > lflap02_g > lflap03_g > lflap04_g > lflap05_g (12 cm)
  flap from rthigh_g: rflap01_g > rflap02_g > rflap03_g > rflap04_g > rflap05_g (12 cm)
  robe skirt from pelvis_g: cape01_g > cape02_g > cape03_g > cape04_g > cape05_g (10 cm)
  robe skirt from pelvis_g: bflap01_g > bflap02_g > bflap03_g > bflap04_g > bflap05_g (10 cm)
  flap from torsoupr_g: lshldr01_g > lshldr02_g > lshldr03_g (10 cm)
  flap from torsoupr_g: rshldr01_g > rshldr02_g > rshldr03_g (10 cm)
  links: near lshldr01_g~rshldr01_g x3
";

    /// The approved list for KOTOR 2.
    pub const LOOSE_K2: &str = "\
3dgui
  cape from torsoupr_g: cape01_g > cape02_g > cape02_g01 > cape02_g02 > cape02_g03 (52 cm)
mainmenu
  robe skirt from pelvis_g: fflap01_g > fflap02_g > fflap03_g > fflap04_g (21 cm)
  robe skirt from pelvis_g: rflap01_g > rflap02_g > rflap03_g > rflap04_g > rflap05_g (25 cm)
  robe skirt from pelvis_g: lflap01_g > lflap02_g > lflap03_g > lflap04_g > lflap05_g (27 cm)
  cape from torsoupr_g: cape01_g > cape02_g > cape02_g01 > cape02_g02 > cape02_g03 (51 cm)
  links: near fflap01_g~lflap01_g x5, near fflap01_g~rflap01_g x5
mainmenu03
  cape from torsoupr_g: lcape01 > lcape02 > lcape03 > lcape04 (46 cm)
  cape from torsoupr_g: rcape01 > rcape02 > rcape03 > rcape04 (40 cm)
  cape from torsoupr_g: mcape01 > mcape02 > mcape03 > mcape04 (43 cm)
  links: skin lcape01~mcape01 x4, skin rcape01~mcape01 x4
mainmenu04
  sleeve from rforearm_g: rsleeve1_g > rsleeve2_g (11 cm)
  sleeve from lforearm_g: lsleeve1_g > lsleeve2_g (11 cm)
  hood from head_g: mhood_g > mfhood_g (15 cm)
  hood from head_g: lhood_g (10 cm)
  hood from head_g: rhood_g (10 cm)
  links: near mhood_g~lhood_g x2, near mhood_g~rhood_g x2
mainmenu06
  cape from torsoupr_g: lcape01 > lcape02 > lcape03 > lcape04 (46 cm)
  cape from torsoupr_g: rcape01 > rcape02 > rcape03 > rcape04 (40 cm)
  cape from torsoupr_g: mcape01 > mcape02 > mcape03 > mcape04 (43 cm)
  links: skin lcape01~mcape01 x4, skin rcape01~mcape01 x4
mainmenu_model
  robe skirt from pelvis_g: fflap01_g > fflap02_g > fflap03_g > fflap04_g (22 cm)
  robe skirt from pelvis_g: rflap01_g > rflap02_g > rflap03_g > rflap04_g > rflap05_g (25 cm)
  robe skirt from pelvis_g: lflap01_g > lflap02_g > lflap03_g > lflap04_g > lflap05_g (27 cm)
  cape from torsoupr_g: cape01_g > cape02_g > cape02_g01 > cape02_g02 > cape02_g03 (52 cm)
  links: near fflap01_g~lflap01_g x5, near fflap01_g~rflap01_g x5
n_darkjhif
  robe skirt from torso_g: mrobe1_g > mrobe2_g > mrobe3_g (33 cm)
  robe skirt from torso_g: rrobe1_g > rrobe2_g > rrobe3_g (40 cm)
  robe skirt from torso_g: lrobe1_g > lrobe2_g > lrobe3_g (40 cm)
  links: skin mrobe1_g~lrobe1_g x3, skin mrobe1_g~rrobe1_g x3
n_darkjhim
  robe skirt from torso_g: rrobe1_g > rrobe2_g > rrobe3_g (42 cm)
  robe skirt from torso_g: lrobe1_g > lrobe2_g > lrobe3_g (43 cm)
  robe skirt from torso_g: mrobe1_g > mrobe2_g > mrobe3_g (40 cm)
  links: skin lrobe1_g~mrobe1_g x3, skin rrobe1_g~mrobe1_g x3
n_darthmalak
  robe skirt from pelvis_g: cloth_15_g > [cloth_16_g > cloth_18_g (40 cm) | cloth_26_g > cloth_27_g (40 cm)]
  robe skirt from pelvis_g: cloth_9_g > [cloth_10_g > cloth_11_g > cloth_17_g (40 cm) | cloth_20_g > cloth_21_g > cloth_22_g (43 cm)]
  robe skirt from pelvis_g: cloth_12_g > [cloth_23_g > cloth_24_g > cloth_25_g (38 cm) | cloth_13_g > cloth_14_g > cloth_19_g (35 cm)]
  cape from torsoupr_g: cloth_1_g > [cloth_2_g > cloth_4_g > cloth_6_g (60 cm) | cloth_3_g > cloth_5_g > cloth_7_g > cloth_8_g (35 cm)]
  links: branch cloth_10_g|cloth_20_g x1, branch cloth_16_g|cloth_26_g x1, branch cloth_23_g|cloth_13_g x1, branch cloth_2_g|cloth_3_g x1, root cloth_12_g x4, root cloth_15_g x3, root cloth_1_g x5, root cloth_9_g x4
n_darthmalak02
  cape from torsoupr_g: cape01_g > cape02_g > cape02_g01 > cape02_g02 > cape02_g03 (49 cm)
n_darthmalak03
  cape from torsoupr_g: cape01_g > cape02_g > cape02_g01 > cape02_g02 > cape02_g03 (49 cm)
n_darthnihilus
  cape from torsoupr_g: lcape01 > lcape02 > lcape03 > lcape04 (46 cm)
  cape from torsoupr_g: rcape01 > rcape02 > rcape03 > rcape04 (40 cm)
  cape from torsoupr_g: mcape01 > mcape02 > mcape03 > mcape04 (43 cm)
  links: skin lcape01~mcape01 x4, skin rcape01~mcape01 x4
n_darthrevan
  cape from torsoupr_g: cape01_g > cape02_g > cape03_g > cape04_g > cape05_g (41 cm)
  hood from head_g: hoodl_g (6 cm)
  hood from head_g: hood_g (11 cm)
  hood from head_g: hoodr_g (9 cm)
  flap from lshin_g: l_robe_g (14 cm)
  flap from rshin_g: r_robe_g (14 cm)
  flap from pelvis_g: belt01_g > belt02_g > belt03_g > belt04_g > belt05_g (20 cm)
  links: near hoodl_g~hood_g x1
n_darthrevanf
  cape from torsoupr_g: cape01_g > cape02_g > cape03_g > cape04_g > cape05_g (41 cm)
  flap from lshin_g: l_robe_g (14 cm)
  flap from rshin_g: r_robe_g (14 cm)
  flap from pelvis_g: belt01_g > belt02_g > belt03_g > belt04_g > belt05_g (20 cm)
n_darthrevanm
  cape from torsoupr_g: cape01_g > cape02_g > cape03_g > cape04_g > cape05_g (41 cm)
  flap from lshin_g: l_robe_g (14 cm)
  flap from rshin_g: r_robe_g (14 cm)
  flap from pelvis_g: belt01_g > belt02_g > belt03_g > belt04_g > belt05_g (20 cm)
n_jedirobem
  robe skirt from pelvis_g: mrobe1_g > mrobe2_g > mrobe3_g (32 cm)
  robe skirt from pelvis_g: lrobe1_g > lrobe2_g > lrobe3_g (33 cm)
  robe skirt from pelvis_g: rrobe1_g > rrobe2_g > rrobe3_g (36 cm)
  robe skirt from pelvis_g: frobe1_g > frobe2_g (23 cm)
  sleeve from rforearm_g: rsleeve1_g (22 cm)
  sleeve from lforearm_g: lsleeve1_g (22 cm)
  links: skin lrobe1_g~frobe1_g x3, skin mrobe1_g~lrobe1_g x3, skin mrobe1_g~rrobe1_g x3, skin rrobe1_g~frobe1_g x3
n_mandalorian
  other from rbicep_g: rshldrplate_g (18 cm)
  other from lbicep_g: lshldrplate_g (26 cm)
n_talia
  robe skirt from pelvis_g: frobe1_g > frobe2_g (29 cm)
  robe skirt from torso_g: mrobe1_g > mrobe2_g > mrobe3_g (8 cm)
p_atrisbb
  sleeve from rforearm_g: rsleeve1_g > rsleeve2_g (7 cm)
  sleeve from lforearm_g: lsleeve1_g > lsleeve2_g (7 cm)
p_handmaidenbb
  hood from head_g: mhood_g > mfhood_g (16 cm)
  hood from head_g: rhood_g (21 cm)
  hood from head_g: lhood_g (21 cm)
  links: skin mhood_g~lhood_g x2, skin mhood_g~rhood_g x2
p_handmaidenbd
  hood from head_g: mhood_g > mfhood_g (16 cm)
  hood from head_g: rhood_g (21 cm)
  hood from head_g: lhood_g (21 cm)
  links: skin mhood_g~lhood_g x2, skin mhood_g~rhood_g x2
p_kreia1hbb
  sleeve from rforearm_g: rsleeve1_g > rsleeve2_g (11 cm)
  sleeve from lforearm_g: lsleeve1_g > lsleeve2_g (11 cm)
  hood from head_g: mhood_g > mfhood_g (15 cm)
  hood from head_g: lhood_g (10 cm)
  hood from head_g: rhood_g (10 cm)
  links: near lhood_g~rhood_g x1, near mhood_g~lhood_g x2, near mhood_g~rhood_g x2
p_kreia1hstunt01
  sleeve from rforearm_g: rsleeve1_g > rsleeve2_g (11 cm)
  sleeve from lforearm_g: lsleeve1_g > lsleeve2_g (11 cm)
  hood from head_g: mhood_g > mfhood_g (15 cm)
  hood from head_g: lhood_g (10 cm)
  hood from head_g: rhood_g (10 cm)
  links: near mhood_g~lhood_g x2, near mhood_g~rhood_g x2
p_kreiabb
  sleeve from rforearm_g: rsleeve1_g > rsleeve2_g (11 cm)
  sleeve from lforearm_g: lsleeve1_g > lsleeve2_g (11 cm)
  hood from head_g: mhood_g > mfhood_g (15 cm)
  hood from head_g: lhood_g (10 cm)
  hood from head_g: rhood_g (10 cm)
  links: near mhood_g~lhood_g x2, near mhood_g~rhood_g x2
p_kreiaevil02
  sleeve from rforearm_g: rsleeve1_g > rsleeve2_g (11 cm)
  sleeve from lforearm_g: lsleeve1_g > lsleeve2_g (11 cm)
  hood from head_g: mhood_g > mfhood_g (15 cm)
  hood from head_g: lhood_g (10 cm)
  hood from head_g: rhood_g (10 cm)
  links: near mhood_g~lhood_g x2, near mhood_g~rhood_g x2
p_kreiaevil0hbb
  sleeve from rforearm_g: rsleeve1_g > rsleeve2_g (11 cm)
  sleeve from lforearm_g: lsleeve1_g > lsleeve2_g (11 cm)
  hood from head_g: mhood_g > mfhood_g (15 cm)
  hood from head_g: lhood_g (10 cm)
  hood from head_g: rhood_g (10 cm)
  links: near mhood_g~lhood_g x2, near mhood_g~rhood_g x2
p_kreiaevilbb
  sleeve from rforearm_g: rsleeve1_g > rsleeve2_g (11 cm)
  sleeve from lforearm_g: lsleeve1_g > lsleeve2_g (11 cm)
  hood from head_g: mhood_g > mfhood_g (15 cm)
  hood from head_g: lhood_g (10 cm)
  hood from head_g: rhood_g (10 cm)
  links: near mhood_g~lhood_g x2, near mhood_g~rhood_g x2
p_kreiastunt
  sleeve from rforearm_g: rsleeve1_g > rsleeve2_g (11 cm)
  sleeve from lforearm_g: lsleeve1_g > lsleeve2_g (11 cm)
  hood from head_g: rhood_g (10 cm)
  hood from head_g: mhood_g > mfhood_g (15 cm)
  hood from head_g: lhood_g (10 cm)
  links: near mhood_g~lhood_g x2, near rhood_g~mhood_g x2
pfbim
  robe skirt from pelvis_g: frobe1_g > frobe2_g (24 cm)
  sleeve from rforearm_g: rsleeve1_g (7 cm)
  sleeve from lforearm_g: lsleeve1_g (15 cm)
  robe skirt from torso_g: mrobe1_g > mrobe2_g > mrobe3_g (43 cm)
  robe skirt from torso_g: rrobe1_g > rrobe2_g > rrobe3_g (46 cm)
  robe skirt from torso_g: lrobe1_g > lrobe2_g > lrobe3_g (46 cm)
  links: skin mrobe1_g~lrobe1_g x3, skin mrobe1_g~rrobe1_g x3, around frobe1_g~lrobe1_g x3, around frobe1_g~rrobe1_g x3
pfbl
  robe skirt from torso_g: mrobe1_g > mrobe2_g (20 cm)
  robe skirt from pelvis_g: frobe1_g > frobe2_g (17 cm)
pfbmm
  robe skirt from torso_g: mrobe1_g > mrobe2_g > mrobe3_g (5 cm)
  robe skirt from torso_g: rrobe1_g > rrobe2_g > rrobe3_g (8 cm)
  robe skirt from torso_g: lrobe1_g > lrobe2_g > lrobe3_g (8 cm)
  links: skin mrobe1_g~lrobe1_g x3, skin mrobe1_g~rrobe1_g x3
pfbnm
  robe skirt from pelvis_g: frobe1_g > frobe2_g (27 cm)
  sleeve from rforearm_g: rsleeve1_g > rsleeve2_g (8 cm)
  sleeve from lforearm_g: lsleeve1_g > lsleeve2_g (8 cm)
  robe skirt from torso_g: mrobe1_g > mrobe2_g > mrobe3_g (33 cm)
  robe skirt from torso_g: rrobe1_g > rrobe2_g > rrobe3_g (37 cm)
  robe skirt from torso_g: lrobe1_g > lrobe2_g > lrobe3_g (38 cm)
  links: skin mrobe1_g~lrobe1_g x3, skin mrobe1_g~rrobe1_g x3, around frobe1_g~lrobe1_g x3, around frobe1_g~rrobe1_g x3
pmbim
  robe skirt from pelvis_g: frobe1_g > frobe2_g (20 cm)
  sleeve from rforearm_g: rsleeve1_g (21 cm)
  sleeve from lforearm_g: lsleeve1_g (21 cm)
  robe skirt from torso_g: rrobe1_g > rrobe2_g > rrobe3_g (38 cm)
  robe skirt from torso_g: lrobe1_g > lrobe2_g > lrobe3_g (41 cm)
  robe skirt from torso_g: mrobe1_g > mrobe2_g > mrobe3_g (41 cm)
  links: skin lrobe1_g~mrobe1_g x3, skin rrobe1_g~mrobe1_g x3, around frobe1_g~lrobe1_g x3, around frobe1_g~rrobe1_g x3
pmbmm
  robe skirt from torso_g: rrobe1_g > rrobe2_g > rrobe3_g (6 cm)
  robe skirt from torso_g: lrobe1_g > lrobe2_g > lrobe3_g (7 cm)
  robe skirt from torso_g: mrobe1_g > mrobe2_g > mrobe3_g (5 cm)
  links: skin lrobe1_g~mrobe1_g x3, skin rrobe1_g~mrobe1_g x3
pmbnm
  robe skirt from pelvis_g: frobe1_g > frobe2_g (23 cm)
  sleeve from rforearm_g: rsleeve1_g > rsleeve2_g (13 cm)
  sleeve from lforearm_g: lsleeve1_g > lsleeve2_g (13 cm)
  robe skirt from torso_g: rrobe1_g > rrobe2_g > rrobe3_g (39 cm)
  robe skirt from torso_g: lrobe1_g > lrobe2_g > lrobe3_g (41 cm)
  robe skirt from torso_g: mrobe1_g > mrobe2_g > mrobe3_g (41 cm)
  links: skin lrobe1_g~mrobe1_g x3, skin rrobe1_g~mrobe1_g x3, around frobe1_g~lrobe1_g x3, around frobe1_g~rrobe1_g x3
";
}

#[test]
fn cut_clip_separates_body_29_from_camera_39() {
    use fmt_odyssey::dlg::{camera_cut_clip, cut_clip};
    assert_eq!(cut_clip(1028), Some(("cut029".into(), false)));
    assert_eq!(cut_clip(1228), Some(("cut029w".into(), false)));
    assert_eq!(cut_clip(1428), Some(("cut029l".into(), true)));
    assert_eq!(cut_clip(1628), Some(("cut029wl".into(), true)));
    assert_eq!(camera_cut_clip(1028), Some(("cut039".into(), false)));
    assert_eq!(camera_cut_clip(1228), Some(("cut039w".into(), false)));
    assert_eq!(camera_cut_clip(1428), Some(("cut039l".into(), true)));
    assert_eq!(camera_cut_clip(1628), Some(("cut039wl".into(), true)));
    assert_eq!(cut_clip(1038), Some(("cut039".into(), false)));
    assert_eq!(camera_cut_clip(1038), Some(("cut039".into(), false)));
}

/// Which mods for kjk each command reads (`kjk::mods_taken_for`, proposed
/// 2026-12-10, awaiting approval). `detail-bake`, which bakes the official
/// lighting download, reads only the additions kjk ships. So does `play`
/// with `KJK_FITTED_DUMP` set, which writes the lights that bake starts
/// from. `play` without it reads every mod. `games` reads none, with the
/// variable set or not. No installs.
#[cfg(feature = "rig")]
#[test]
fn mods_read_by_each_command() {
    use kjk::{Mods, mods_taken_for};

    let bake = ["kjk", "detail-bake", "tar_m03ae", "--lights", "lights.txt"];
    let cases: [(&[&str], bool, Mods); 6] = [
        (&bake, false, Mods::Shipped),
        (&bake, true, Mods::Shipped),
        (
            &["kjk", "play", "--stage", "tar_m03ae"],
            true,
            Mods::Shipped,
        ),
        (&["kjk", "play", "--stage", "tar_m03ae"], false, Mods::All),
        (&["kjk", "games"], false, Mods::None),
        (&["kjk", "games"], true, Mods::None),
    ];
    for (args, dump, mods) in cases {
        assert_eq!(
            mods_taken_for(args, dump),
            Ok(mods),
            "{} with a dump {dump}",
            args.join(" ")
        );
    }
}

/// `level_edit::shipped`, the additions kjk ships for the games' own levels
/// (`docs/LEVEL-EDIT.md`, "Additions that ship with kjk"), and the two
/// kinds of prop made for them. A level's kjk-only content reads back with
/// a Jedi Academy prop, a KOTOR prop with its box and a panel with its
/// size, tile and offset, and a Jedi Academy prop is written as it was
/// before props had kinds. A shipped file's text reads back as the
/// additions it was written from. A file that names another module, or
/// that holds a light, is refused, and what ships of a level leaves out
/// its lights, its lamps and its sun and names each. The editor names a
/// new panel `panel-1`, changes a panel and keeps its name, undoes the
/// change, and refuses a panel without a texture, with a side under 2 cm
/// or with a tile of 0. A solid panel is solid as itself, a solid KOTOR
/// prop as its box at its scale, and a Jedi Academy prop has no box.
/// Every shipped file built into the program reads. No installs.
#[test]
fn level_edit_shipped_additions() {
    use level_edit::area::NEW_PANEL;
    use level_edit::lights::PlacedLight;
    use level_edit::{Edit, Editor, KjkArea, Project, Prop, PropKind, Target, git, shipped};

    let crate_prop = Prop {
        name: "crate".into(),
        model: "models/map_objects/factory/s_crate_01.md3".into(),
        position: [1.0, 2.0, 3.0],
        yaw: 90.0,
        scale: 1.5,
        solid: true,
        kind: PropKind::JediAcademy,
    };
    let chair = Prop {
        name: "chair".into(),
        model: "plc_chair1".into(),
        position: [4.0, 5.0, 6.0],
        yaw: 0.0,
        scale: 2.0,
        solid: true,
        kind: PropKind::Kotor {
            low: [-0.5, -0.25, 0.0],
            high: [0.5, 0.25, 1.0],
        },
    };
    let mut panel = Prop::panel("cover".into(), "LDA_Wall01", [1.0, 2.0, 3.0]);
    panel.solid = false;
    panel.kind = PropKind::Panel {
        size: [3.0, 0.1, 1.5],
        tile: 2.5,
        offset: [0.25, -0.5],
    };
    // A panel's texture is kept in lowercase, as the games name files.
    assert_eq!(panel.model, "lda_wall01");

    // A level's kjk-only content reads back with each kind of prop.
    let before = KjkArea {
        props: vec![crate_prop.clone()],
        ..KjkArea::default()
    };
    let old_text = before.write();
    assert!(!old_text.contains("source"), "{old_text}");
    assert!(!old_text.contains("[[panel]]"), "{old_text}");
    let kjk = KjkArea {
        props: vec![crate_prop.clone(), panel.clone(), chair.clone()],
        ..KjkArea::default()
    };
    let text = kjk.write();
    assert_eq!(KjkArea::parse(&text).unwrap(), kjk, "{text}");

    // A shipped file reads back as the additions it was written from.
    let file = shipped::text("DANM13", "M13AA", &kjk);
    let read = shipped::parse("K1", "danm13", &file).unwrap();
    assert_eq!((read.game.as_str(), read.module.as_str()), ("k1", "danm13"));
    assert_eq!(read.area, "m13aa");
    assert_eq!(read.kjk, kjk);
    // Another text has another digest, so a bake made for one never meets
    // the other.
    let other = shipped::text("danm13", "m13aa", &before);
    assert_ne!(
        shipped::parse("k1", "danm13", &other).unwrap().digest,
        read.digest
    );
    // The file must be its module's, and may hold only what ships.
    let refused = shipped::parse("k1", "danm14aa", &file).unwrap_err();
    assert!(refused.contains("danm13"), "{refused}");
    let lit = KjkArea {
        lights: vec![PlacedLight {
            at: [4.0, 5.0, 2.5],
            colour: [1.0, 0.9, 0.7],
            radius: 6.0,
            ..PlacedLight::default()
        }],
        sun: Some(level_edit::area::SunLight {
            at: [0.0, 0.0, 500.0],
            colour: [0.4, 0.4, 0.4],
            multiplier: 1.0,
            radius: 2000.0,
        }),
        ..kjk.clone()
    };
    let (kept, left) = shipped::kept(&lit);
    assert_eq!(kept, kjk);
    assert_eq!(left, ["1 light", "1 sun"]);
    let refused = shipped::parse("k1", "danm13", &shipped::text("danm13", "m13aa", &lit));
    assert!(refused.unwrap_err().contains("1 light"));

    // The editor: a new panel's name, a change, an undo and the refusals.
    let folder = std::env::temp_dir().join(format!("kjk-shipped-{}", std::process::id()));
    let mut editor = Editor::new(Project::new(&folder, "k1", "danm13", "m13aa", git::empty()));
    let new = Prop::panel(String::new(), "lda_wall01", [0.0; 3]);
    editor.apply(Edit::AddProp(new.clone())).unwrap();
    assert_eq!(editor.selected, Some(Target::Prop(0)));
    assert_eq!(editor.project.kjk.props[0].name, "panel-1");
    let (size, tile) = NEW_PANEL;
    let changed = Prop {
        name: "another name".into(),
        kind: PropKind::Panel {
            size,
            tile: tile * 2.0,
            offset: [0.5, 0.0],
        },
        ..new.clone()
    };
    editor.apply(Edit::SetProp(0, changed.clone())).unwrap();
    assert_eq!(editor.project.kjk.props[0].name, "panel-1");
    assert_eq!(editor.project.kjk.props[0].kind, changed.kind);
    assert!(editor.undo());
    assert_eq!(editor.project.kjk.props[0].kind, new.kind);
    assert!(editor.apply(Edit::SetProp(3, changed.clone())).is_err());
    for bad in [
        Prop {
            model: String::new(),
            ..new.clone()
        },
        Prop {
            kind: PropKind::Panel {
                size: [2.0, 0.01, 2.0],
                tile,
                offset: [0.0; 2],
            },
            ..new.clone()
        },
        Prop {
            kind: PropKind::Panel {
                size,
                tile: 0.0,
                offset: [0.0; 2],
            },
            ..new.clone()
        },
    ] {
        assert!(editor.apply(Edit::AddProp(bad.clone())).is_err(), "{bad:?}");
        assert!(editor.apply(Edit::SetProp(0, bad)).is_err());
    }
    assert_eq!(editor.project.kjk.props.len(), 1);

    // What each kind is solid as.
    assert_eq!(crate_prop.solid_box(), None);
    let solid = Prop {
        solid: true,
        ..panel.clone()
    }
    .solid_box()
    .unwrap();
    assert_eq!(solid.size, [3.0, 0.1, 1.5]);
    assert_eq!(solid.centre, [1.0, 2.0, 3.75]);
    let solid = chair.solid_box().unwrap();
    assert_eq!(solid.size, [2.0, 1.0, 2.0]);
    assert_eq!(solid.centre, [4.0, 5.0, 7.0]);

    // Every shipped file built into the program reads.
    let (_, notes) = shipped::read();
    assert_eq!(notes, Vec::<String>::new());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn airborne_shotgun_spread_stays_fixed() {
    probed(
        "airborne shotgun spread",
        &sim::bloom_shot_probes::airborne_shotgun_spread_probes(),
        1,
    );
}

#[test]
fn back_attack_hostile_only() {
    probed(
        "back attack hostile only",
        &sim::talk_end_probes::back_attack_hostile_only_probes(),
        1,
    );
}

#[test]
fn blackout_gap_holds_attacks() {
    probed(
        "blackout gap holds attacks",
        &sim::talk_end_probes::blackout_holds_attack_probes(),
        1,
    );
}

#[test]
fn key_required_unlock_action() {
    probed(
        "key required unlock action",
        &sim::uses::key_required_unlock_action_probes(),
        1,
    );
}

#[test]
fn door_opening_blocks_until_clear() {
    probed(
        "door opening blocks until clear",
        &sim::uses::door_opening_blocks_probes(),
        1,
    );
}

#[test]
fn seen_templates_persist_after_loss() {
    probed(
        "seen templates persist after loss",
        &sim::inventory::probes::seen_templates_probes(),
        1,
    );
}

#[test]
fn single_player_pick_records_reply() {
    probed(
        "single player pick records reply",
        &sim::talk_end_probes::single_player_pick_records_reply_probes(),
        1,
    );
}

#[test]
fn picked_reply_survives_recording() {
    probed(
        "picked reply survives recording",
        &sim::talk_end_probes::picked_reply_survives_recording_probes(),
        2,
    );
}

#[test]
fn current_planet_travel_refused() {
    probed(
        "current planet travel refused",
        &sim::galaxy::current_planet_travel_refused_probes(),
        1,
    );
}

#[test]
fn scripted_attack_damaged_during_held() {
    probed(
        "scripted attack damaged during held",
        &sim::held_probes::scripted_attack_damaged_during_held_probes(),
        1,
    );
}

#[test]
fn companion_door_walk_during_held() {
    probed(
        "companion door walk during held",
        &sim::uses::companion_door_walk_during_held_probes(),
        1,
    );
}

#[test]
fn zero_reply_dlg_barks_without_entering_conversation() {
    probed(
        "zero reply dlg barks without entering conversation",
        &sim::talk_end_probes::zero_reply_dlg_barks_without_entering_conversation_probes(),
        1,
    );
}

#[test]
fn departing_object_dropped_from_stash() {
    probed(
        "departing object dropped from stash",
        &sim::destroys::departing_object_dropped_from_stash_probes(),
        1,
    );
}

#[test]
fn range_falloff_uses_inverse_distance_curve() {
    probed("range falloff", &audio::probes::range_falloff_probes(), 1);
}

#[test]
fn shotgun_aim_and_crouch_narrow_pellets_while_jump_adds_sway() {
    use sim::combat::bloom::shot_spread_and_sway_with_rules;
    use sim::combat::sheet::Blaster;
    use sim::combat::specials::Shooting;
    use sim::combat::weapons::primary;
    use sim::motion::{MotionState, motion_flags};

    let base_spread = primary(Blaster::Sonic).spread;
    let standing = MotionState {
        ground: Some(sim::motion::Ground::World),
        ..MotionState::standing([0.0; 3], 0.0)
    };
    let shooting = Shooting::default();
    let aiming = Shooting {
        aiming: true,
        ..Shooting::default()
    };
    let crouched = MotionState {
        flags: motion_flags::DUCKED,
        ..standing
    };
    let airborne = MotionState {
        ground: None,
        ..standing
    };

    let (hip_cone, hip_sway) = shot_spread_and_sway_with_rules(
        &standing,
        &shooting,
        Blaster::Sonic,
        6,
        base_spread,
        0,
        &rules::DEFAULTS,
    );
    let (aim_cone, aim_sway) = shot_spread_and_sway_with_rules(
        &standing,
        &aiming,
        Blaster::Sonic,
        6,
        base_spread,
        0,
        &rules::DEFAULTS,
    );
    let (crouch_cone, crouch_sway) = shot_spread_and_sway_with_rules(
        &crouched,
        &shooting,
        Blaster::Sonic,
        6,
        base_spread,
        0,
        &rules::DEFAULTS,
    );
    let (crouch_aim_cone, crouch_aim_sway) = shot_spread_and_sway_with_rules(
        &crouched,
        &aiming,
        Blaster::Sonic,
        6,
        base_spread,
        0,
        &rules::DEFAULTS,
    );
    let (jump_cone, jump_sway) = shot_spread_and_sway_with_rules(
        &airborne,
        &shooting,
        Blaster::Sonic,
        6,
        base_spread,
        0,
        &rules::DEFAULTS,
    );

    assert!(aim_cone < hip_cone);
    assert!(crouch_cone < hip_cone);
    assert!(crouch_aim_cone < aim_cone);
    assert_eq!(aim_sway, 0.0);
    assert!(crouch_sway > 0.0 && crouch_sway < hip_sway);
    assert_eq!(crouch_aim_sway, 0.0);
    assert_eq!(jump_cone, hip_cone);
    assert!(jump_sway > hip_sway);
}

#[test]
fn door_zero_open_ms_does_not_block() {
    let door = sim::ObjectState {
        state: 1,
        opening_ms: 0,
        ..sim::ObjectState::GONE
    };
    assert!(!door.blocking_opening(0));
    assert!(!door.blocking_opening(1000));
    let active = sim::ObjectState {
        opening_ms: 900,
        ..door
    };
    assert!(!active.blocking_opening(0));
    assert!(active.blocking_opening(1000));
}

#[test]
fn dual_wield_baton_hits() {
    probed(
        "dual wield baton hits",
        &sim::strikes::dual_wield_baton_probes(),
        2,
    );
}

#[test]
fn covers_world_distinguishes_opaque_menus_popups_and_quiet_screens() {
    use std::sync::Arc;

    use fmt_odyssey::gui::{Gui, Rect};
    use ui::assets::Assets;
    use ui::draw::{Sizing, TextureId, Textures};
    use ui::input::UiInput;
    use ui::screen::Stack;
    use ui::skin::Source;
    use ui::vm::ViewModel;

    struct TestAssets {
        layouts: std::collections::HashMap<String, Gui>,
        sizing: Sizing,
    }

    impl Textures for TestAssets {
        fn texture(&mut self, _: Source, _: &str) -> Option<TextureId> {
            None
        }
        fn size(&self, _: TextureId) -> (u32, u32) {
            (16, 16)
        }
        fn additive(&self, _: TextureId) -> bool {
            false
        }
        fn font(
            &mut self,
            _: Source,
            _: &str,
        ) -> Option<(TextureId, Arc<asset_odyssey::font::Font>)> {
            None
        }
        fn text(&self, _: Source, _: u32) -> Option<Vec<u8>> {
            None
        }
        fn sizing(&self) -> Sizing {
            self.sizing
        }
        fn set_sizing(&mut self, sizing: Sizing) {
            self.sizing = sizing;
        }
    }

    impl Assets for TestAssets {
        fn layout(&mut self, name: &str) -> Result<(Gui, Source), String> {
            self.layouts
                .get(name)
                .cloned()
                .map(|gui| (gui, Source::Skin))
                .ok_or_else(|| format!("{name}: missing"))
        }
        fn layout_in(&mut self, name: &str, _: Source) -> Result<Gui, String> {
            self.layout(name).map(|(gui, _)| gui)
        }
        fn layout_is_mod(&self, _: &str, _: Source) -> bool {
            false
        }
    }

    let root_gui = |width: i32, height: i32| Gui {
        tag: "TGuiPanel".into(),
        extent: Rect {
            left: 0,
            top: 0,
            width,
            height,
        },
        border: None,
        color: None,
        alpha: None,
        controls: Vec::new(),
        unread: Vec::new(),
    };

    let mut assets = TestAssets {
        layouts: std::collections::HashMap::from([
            ("top".into(), root_gui(800, 600)),
            ("inventory".into(), root_gui(800, 600)),
            ("loadscreen".into(), root_gui(800, 600)),
        ]),
        sizing: Sizing::default(),
    };
    let vm = ViewModel::default();
    let input = UiInput {
        window: (800.0, 600.0),
        scale_factor: 1.0,
        ..UiInput::default()
    };

    let mut stack = Stack::new(ui::screens::open);
    stack.step(&mut assets, &vm, &input);
    assert!(!stack.covers_world());

    assert!(stack.open("loading", &vm));
    stack.step(&mut assets, &vm, &input);
    assert!(!stack.covers_world());
    stack.clear();

    assert!(stack.open("inventory", &vm));
    stack.step(&mut assets, &vm, &input);
    assert!(stack.covers_world());
}

/// A character's streamed lightning and drain strikes (`ForceState::streams`)
/// come back from a snapshot exactly as they were, and go on exactly as in
/// the world that made the snapshot. Each case is a list of steps. A step
/// starts a strike's stream or deals the slices that are due. One state
/// takes the steps alone. A second state takes the same steps and goes
/// through a snapshot's bytes after each one. Every step must return the
/// same slices from both, and the two states must stay equal. Two worlds,
/// one restored from the case's last snapshot and one from its decoded
/// bytes, are then stepped for three seconds and must stay equal.
#[test]
fn streams_survive_a_snapshot() {
    use sim::combat::force::{Flow, ForceState};

    const EVERY_MS: u64 = 250;
    const SLICES: u8 = 8;
    const TOTAL: i32 = 800;

    #[derive(Debug, Clone, Copy)]
    enum Step {
        /// A strike from this caster of this kind, at this time.
        Start(u32, Flow, u64),
        /// The slices due by this time.
        Deal(u64),
    }
    use Step::{Deal, Start};

    fn take(state: &mut ForceState, step: Step) -> Vec<(sim::SimId, Flow, i32)> {
        match step {
            Start(by, flow, at) => {
                let by = sim::SimId(by);
                let first = state.stream(by, flow, TOTAL, SLICES, (at, EVERY_MS));
                vec![(by, flow, first)]
            }
            Deal(until) => state.due_slices(until, EVERY_MS),
        }
    }

    let hurt = Flow::Hurt(None);
    let cases: [(&str, &[Step]); 5] = [
        (
            "one stream runs out",
            &[Start(1, hurt, 0), Deal(250), Deal(1750), Deal(4000)],
        ),
        (
            "the first of two ends, then a third starts",
            &[
                Start(1, hurt, 0),
                Start(2, hurt, 1000),
                Deal(1750),
                Start(3, hurt, 1800),
                Deal(2050),
                Deal(5000),
            ],
        ),
        (
            "the middle of three ends, then a fourth starts",
            &[
                Start(1, Flow::Heal, 0),
                Start(2, hurt, 100),
                Start(3, Flow::Pool, 200),
                Start(1, Flow::Heal, 1000),
                Deal(1850),
                Start(4, hurt, 1900),
                Deal(2150),
                Deal(6000),
            ],
        ),
        (
            "two end at once, then two start",
            &[
                Start(1, hurt, 0),
                Start(2, hurt, 0),
                Start(3, hurt, 500),
                Start(1, Flow::Heal, 500),
                Deal(1750),
                Start(2, Flow::Pool, 1800),
                Start(3, Flow::Heal, 1800),
                Deal(2300),
                Deal(6000),
            ],
        ),
        (
            "a fifth strike finds every slot taken",
            &[
                Start(1, hurt, 0),
                Start(2, hurt, 0),
                Start(3, hurt, 0),
                Start(0, hurt, 0),
                Start(1, Flow::Heal, 0),
                Deal(500),
                Deal(1750),
                Start(1, Flow::Heal, 1800),
                Deal(6000),
            ],
        ),
    ];

    let setup = Setup::pinned();
    let arena = sim::Level::arena();
    let base = sim::SimWorld::new(setup.world, arena.clone())
        .expect("an arena world")
        .snapshot();
    let target = base
        .entities
        .iter()
        .position(|entity| entity.fighter.is_some())
        .expect("a fighter in the arena");
    // The state inside a snapshot, and inside the snapshot its bytes decode to.
    let stored = |state: ForceState| {
        let mut snapshot = base.clone();
        snapshot.entities[target]
            .fighter
            .as_mut()
            .expect("a fighter")
            .force = state;
        let decoded = sim::Snapshot::decode(&snapshot.encode()).expect("its own bytes");
        (snapshot, decoded)
    };

    for (name, steps) in cases {
        let mut live = ForceState::default();
        let mut loaded = ForceState::default();
        for (at, step) in steps.iter().enumerate() {
            assert_eq!(
                take(&mut live, *step),
                take(&mut loaded, *step),
                "{name}: step {at} ({step:?}) dealt other slices after a snapshot"
            );
            let (snapshot, decoded) = stored(loaded);
            assert_eq!(
                decoded, snapshot,
                "{name}: the snapshot after step {at} ({step:?}) did not come back as it was"
            );
            loaded = decoded.entities[target].fighter.expect("a fighter").force;
            assert_eq!(
                loaded, live,
                "{name}: the streams after step {at} ({step:?}) changed in a snapshot"
            );
        }

        // The streams as they stood before the case's last two steps, in
        // two worlds that deal them out.
        let mut state = ForceState::default();
        for step in &steps[..steps.len() - 2] {
            take(&mut state, *step);
        }
        let (snapshot, decoded) = stored(state);
        let mut worlds = [snapshot, decoded].map(|start| {
            sim::SimWorld::from_snapshot(&start, arena.clone()).expect("a world from a snapshot")
        });
        let from = base.tick;
        for tick in from + 1..=from + 375 {
            let [made, restored] = worlds.each_mut().map(|world| {
                sim::step(
                    world,
                    tick,
                    &sim::TickInput::default(),
                    setup.rate.msec(tick),
                    sim::StepReason::Authority,
                )
            });
            assert_eq!(
                restored, made,
                "{name}: the world restored from the snapshot's bytes went another way at tick {tick}"
            );
        }
    }
}

/// Some triggers in Echoes of the Republic list their four corners in an
/// order that makes two edges cross (`sley99ad`'s `sleycut1` and `740KOR`'s
/// `to_745kor`). Such a trigger covers the whole four-sided area its
/// corners make, its middle included. A concave trigger whose edges do not
/// cross still leaves out its notch (QUIRKS Q-0024). No installs (proposed
/// 2026-12-06, awaiting approval).
#[test]
fn bowtie_trigger_outline() {
    use sim::module::inside_outline;
    // Pattern 1: edges (1,2) and (3,0) cross (Z-order: TL, TR, BL, BR).
    let z_quad = [
        [-2.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [-2.0, 3.0, 0.0],
        [2.0, 3.0, 0.0],
    ];
    for p in [[0.0, 1.5], [-1.5, 0.5], [1.5, 2.5], [0.0, 0.5], [0.0, 2.5]] {
        assert!(inside_outline(&z_quad, p), "z_quad must contain {p:?}");
    }
    for p in [[-3.0, 1.5], [3.0, 1.5], [0.0, -0.5], [0.0, 3.5]] {
        assert!(!inside_outline(&z_quad, p), "z_quad must exclude {p:?}");
    }
    // Pattern 2: edges (0,1) and (2,3) cross.
    let x_quad = [
        [0.0, 0.0, 0.0],
        [2.0, 2.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, 2.0, 0.0],
    ];
    for p in [
        [1.0, 1.0],
        [0.25, 1.0],
        [1.75, 1.0],
        [1.0, 0.25],
        [1.0, 1.75],
    ] {
        assert!(inside_outline(&x_quad, p), "x_quad must contain {p:?}");
    }
    assert!(!inside_outline(&x_quad, [-0.5, 1.0]));
    assert!(!inside_outline(&x_quad, [2.5, 1.0]));
    // Non-self-intersecting concave L-shape (Q-0024): notch stays outside.
    let l_shape = [
        [0.0, 0.0, 0.0],
        [4.0, 0.0, 0.0],
        [4.0, 2.0, 0.0],
        [2.0, 2.0, 0.0],
        [2.0, 4.0, 0.0],
        [0.0, 4.0, 0.0],
    ];
    assert!(inside_outline(&l_shape, [1.0, 1.0]));
    assert!(inside_outline(&l_shape, [1.0, 3.0]));
    assert!(inside_outline(&l_shape, [3.0, 1.0]));
    assert!(!inside_outline(&l_shape, [3.0, 3.0]));
}

/// A closed static door that names another module is no target, the
/// transition banner does not name it, and using it does nothing, as in
/// both games' programs. Echoes of the Republic's sealed doors stay shut
/// this way. Once a script opens a static door, it is still no target, but
/// the banner names it and walking into its doorway leads out. K1's Yavin
/// Space Station works this way. Its access panel opens the static door
/// `yavinarea`, which leads to the Ebon Hawk. No installs (proposed
/// 2026-12-06, awaiting approval).
#[test]
fn static_door_leads_out_only_when_open() {
    probed(
        "static door leads out only when open",
        &sim::talk_end_probes::static_door_leads_out_only_when_open_probes(),
        2,
    );
}

/// An unvoiced computer terminal entry (`ConversationType = 1`) with no
/// delay (`Delay = u32::MAX`) offers its replies right away when one of its
/// worded replies has no condition (Echoes of the Republic's
/// `tatbnthntrterm`, `corbnthntrterm`, `yavgwing`). An entry with only a
/// silent reply still stays up for its reading time. So does an entry whose
/// only worded reply has a condition that fails. No installs (proposed
/// 2026-12-06, awaiting approval).
#[test]
fn computer_terminal_unvoiced_replies_immediate() {
    probed(
        "computer terminal unvoiced replies immediate",
        &sim::talk_end_probes::computer_terminal_unvoiced_replies_immediate_probes(),
        1,
    );
}

/// Constant rest-pose orientation keys baked onto supermodel nodes (such as
/// `S_Male02`'s `teethUa`/`teethLa`) clear their orientations while keeping
/// the `NodeTrack` bound, so `local()` falls back to the child head's own
/// rest orientation without turning the node into a `held` node or dropping
/// zero-length pose clips. Moving orientation tracks remain untouched. No
/// installs (proposed 2026-12-07, awaiting approval).
#[test]
fn strip_rest_orientations_clears_constant_rest_keys_only() {
    use asset_odyssey::anim::{AnimationIr, NodeTrack};
    use asset_odyssey::model::{IDENTITY, NodeIr};

    let rest_rot = [0.0, -0.7069, -0.7073, 0.0];
    let nodes = vec![
        NodeIr {
            name: "teethUa".into(),
            parent: None,
            translation: [0.0; 3],
            rotation: rest_rot,
            world: IDENTITY,
            animated: true,
        },
        NodeIr {
            name: "head_g".into(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated: true,
        },
    ];
    let mut anim = AnimationIr {
        name: "nodno".into(),
        length: 1.0,
        transition: 0.25,
        root: None,
        tracks: vec![
            NodeTrack {
                node: "teethUa".into(),
                positions: vec![],
                orientations: vec![(0.0, rest_rot), (1.0, rest_rot)],
            },
            NodeTrack {
                node: "head_g".into(),
                positions: vec![],
                orientations: vec![
                    (0.0, [0.0, 0.0, 0.0, 1.0]),
                    (0.5, [0.0, 0.0, 0.2588, 0.9659]),
                ],
            },
        ],
        settings: vec![],
        events: vec![],
    };
    anim.strip_rest_orientations(&nodes);
    assert_eq!(anim.tracks.len(), 2);
    assert_eq!(anim.tracks[0].node, "teethUa");
    assert!(anim.tracks[0].orientations.is_empty());
    let child_rest = [0.0, 0.0, 0.0, 1.0];
    let (_, turn) = anim.local(Some(0), ([0.0; 3], child_rest), 1.0, 0.5);
    assert_eq!(turn, child_rest);
    assert_eq!(anim.tracks[1].node, "head_g");
    assert_eq!(anim.tracks[1].orientations.len(), 2);
}

/// Skinned meshes whose per-vertex bone weights sum slightly below 1.0 (such
/// as vanilla `p_mirabb.mdl` Torso v457 at 0.996988 or `pmbnm.mdl` rarm v46
/// at 0.999523) normalize to 1.0 so vertices never pull toward world origin,
/// and degenerate zero-weight vertices bind rigidly to the mesh's own node.
/// No installs (proposed 2026-12-07, awaiting approval).
#[test]
fn skin_normalizes_sub_unit_and_zero_vertex_weights() {
    use asset_odyssey::model::ModelIr;
    use fmt_odyssey::mdl::{Face, Mesh, Model, Node, Skin};

    let dummy = |name: &str, number: u16| Node {
        flags: 1,
        number,
        name: name.to_string(),
        position: [0.0; 3],
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: vec![],
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children: vec![],
        animated: true,
    };
    let skin_mesh = Mesh {
        bounds: [-1.0, -1.0, -1.0, 1.0, 1.0, 1.0],
        textures: [String::new(), String::new(), String::new(), String::new()],
        diffuse: [1.0; 3],
        ambient: [1.0; 3],
        transparency_hint: 0,
        render: true,
        shadow: false,
        lightmapped: false,
        background: false,
        beaming: false,
        rotate_texture: false,
        animate_uv: None,
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0, 0.0]; 3],
        uv2: vec![],
        faces: vec![Face {
            normal: [0.0, 0.0, 1.0],
            distance: 0.0,
            material: 0,
            adjacent: [0xffff; 3],
            vertices: [0, 1, 2],
        }],
        indices: vec![0, 1, 2],
        skin: Some(Skin {
            bone_map: vec![0.0, 1.0, 2.0],
            q_bones: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            t_bones: vec![[0.0; 3]; 3],
            bones: vec![
                [1.0, -1.0, -1.0, -1.0],
                [2.0, 0.0, 1.0, -1.0],
                [-1.0, -1.0, -1.0, -1.0],
            ],
            weights: vec![
                [0.996_988, 0.0, 0.0, 0.0],
                [0.6, 0.299_523, 0.1, 0.0],
                [0.0, 0.0, 0.0, 0.0],
            ],
        }),
        dangly: None,
        aabb: None,
        saber: false,
    };
    let mut root = dummy("root", 0);
    root.mesh = Some(skin_mesh);
    root.children = vec![dummy("lshin_g", 1), dummy("rarm", 2)];
    let model = Model {
        name: "test_skin".into(),
        classification: 4,
        subclassification: 0,
        affected_by_fog: true,
        supermodel: None,
        bounding_box: [-1.0, -1.0, -1.0, 1.0, 1.0, 1.0],
        radius: 1.0,
        animation_scale: 1.0,
        root,
        animations: vec![],
    };
    let ir = ModelIr::from_model(&model);
    let skin = ir.meshes[0].skin.as_ref().expect("skin builds");
    assert!((skin.vertex_weights[0][0] - 1.0).abs() < 1e-6);
    let sum1: f32 = skin.vertex_weights[1].iter().sum();
    assert!((sum1 - 1.0).abs() < 1e-6);
    assert_eq!(skin.vertex_joints[2][0], 0);
    assert_eq!(skin.vertex_weights[2], [1.0, 0.0, 0.0, 0.0]);
}

/// The FSR 3.1 frame-generation gate (`game::frame_gen::evaluate_gate`)
/// enforces hard disable conditions (off, unsupported, failed, MSAA, headless,
/// external FG conflict), bypasses cleanly on non-play and fade/UI/screenshot
/// frames, resets history on cuts/resizes/dt spikes/first active frames, and
/// generates only during steady single-sample play.
#[cfg(feature = "rig")]
#[test]
fn frame_gen_gate_rules() {
    use kjk_game::frame_gen::{FgFrameAction, GateInputs, evaluate_gate};

    let steady = GateInputs {
        enabled_in_settings: true,
        device_supported: true,
        worker_failed: false,
        msaa_samples: 1,
        headless: false,
        external_fg_conflict: false,
        loading_active: false,
        movie_or_splash_active: false,
        fade_alpha: 0.0,
        ui_open: false,
        world_still_active: false,
        window_focused: true,
        window_width: 2560,
        window_height: 1440,
        photo_mode_stopped: false,
        bare_capture: false,
        screenshot_pending: false,
        reshade_depth_debug: false,
        has_scene_camera: true,
        temporal_cut: false,
        config_or_size_changed: false,
        frame_dt_ms: 16.6,
        previous_was_generating_or_reset: true,
    };

    assert_eq!(evaluate_gate(&steady), FgFrameAction::Generate);

    // Hard disable cases
    assert_eq!(
        evaluate_gate(&GateInputs {
            enabled_in_settings: false,
            ..steady
        }),
        FgFrameAction::Disabled
    );
    assert_eq!(
        evaluate_gate(&GateInputs {
            device_supported: false,
            ..steady
        }),
        FgFrameAction::Disabled
    );
    assert_eq!(
        evaluate_gate(&GateInputs {
            worker_failed: true,
            ..steady
        }),
        FgFrameAction::Disabled
    );
    assert_eq!(
        evaluate_gate(&GateInputs {
            msaa_samples: 4,
            ..steady
        }),
        FgFrameAction::Disabled
    );
    assert_eq!(
        evaluate_gate(&GateInputs {
            headless: true,
            ..steady
        }),
        FgFrameAction::Disabled
    );
    assert_eq!(
        evaluate_gate(&GateInputs {
            external_fg_conflict: true,
            ..steady
        }),
        FgFrameAction::Disabled
    );

    // Clean 1x bypass cases
    for (label, case) in [
        (
            "loading",
            GateInputs {
                loading_active: true,
                ..steady
            },
        ),
        (
            "movie_or_splash",
            GateInputs {
                movie_or_splash_active: true,
                ..steady
            },
        ),
        (
            "fade",
            GateInputs {
                fade_alpha: 0.25,
                ..steady
            },
        ),
        (
            "ui_open",
            GateInputs {
                ui_open: true,
                ..steady
            },
        ),
        (
            "world_still",
            GateInputs {
                world_still_active: true,
                ..steady
            },
        ),
        (
            "unfocused",
            GateInputs {
                window_focused: false,
                ..steady
            },
        ),
        (
            "small_window",
            GateInputs {
                window_width: 32,
                window_height: 32,
                ..steady
            },
        ),
        (
            "photo_mode_stopped",
            GateInputs {
                photo_mode_stopped: true,
                ..steady
            },
        ),
        (
            "bare_capture",
            GateInputs {
                bare_capture: true,
                ..steady
            },
        ),
        (
            "screenshot",
            GateInputs {
                screenshot_pending: true,
                ..steady
            },
        ),
        (
            "reshade_depth",
            GateInputs {
                reshade_depth_debug: true,
                ..steady
            },
        ),
        (
            "no_scene_camera",
            GateInputs {
                has_scene_camera: false,
                ..steady
            },
        ),
    ] {
        assert!(
            matches!(evaluate_gate(&case), FgFrameAction::Bypass(_)),
            "expected Bypass for {label}, got {:?}",
            evaluate_gate(&case)
        );
    }

    // History reset cases
    for (label, case) in [
        (
            "first_active_frame",
            GateInputs {
                previous_was_generating_or_reset: false,
                ..steady
            },
        ),
        (
            "temporal_cut",
            GateInputs {
                temporal_cut: true,
                ..steady
            },
        ),
        (
            "config_or_size_changed",
            GateInputs {
                config_or_size_changed: true,
                ..steady
            },
        ),
        (
            "dt_spike",
            GateInputs {
                frame_dt_ms: 400.0,
                ..steady
            },
        ),
    ] {
        assert!(
            matches!(evaluate_gate(&case), FgFrameAction::Reset(_)),
            "expected Reset for {label}, got {:?}",
            evaluate_gate(&case)
        );
    }
}

/// Frame generation mode parsing, default setting (`"off"`), and play-rate
/// halving (`paced_rate_for_fg`) so output FPS respects the player's limit and
/// `PLAY_CEILING`.
#[cfg(feature = "rig")]
#[test]
fn frame_gen_mode_and_pacing_rate() {
    use kjk_game::display::{Display, paced_rate_for_fg};
    use kjk_game::frame_gen::FrameGenMode;

    assert_eq!(FrameGenMode::default(), FrameGenMode::Off);
    assert_eq!(FrameGenMode::named("off"), FrameGenMode::Off);
    assert_eq!(FrameGenMode::named("fsr3"), FrameGenMode::Fsr3);
    assert_eq!(FrameGenMode::named("FSR3"), FrameGenMode::Fsr3);
    assert_eq!(FrameGenMode::Fsr3.name(), "fsr3");
    assert_eq!(FrameGenMode::Off.name(), "off");
    assert!(!FrameGenMode::Off.enabled());
    assert!(FrameGenMode::Fsr3.enabled());

    let mut d = Display::default();
    assert_eq!(d.frame_gen, FrameGenMode::Off);

    // Uncapped play with vsync off -> PLAY_CEILING (240) halves to 120 real FPS
    d.vsync = false;
    d.frame_limit = None;
    assert_eq!(paced_rate_for_fg(&d, false, true, false), Some(240));
    assert_eq!(paced_rate_for_fg(&d, false, true, true), Some(120));

    // Explicit player cap of 144 -> 72 real FPS (144 presented)
    d.frame_limit = Some(144);
    assert_eq!(paced_rate_for_fg(&d, false, true, true), Some(72));

    // Odd cap 165 -> div_ceil(2) = 83 real FPS
    d.frame_limit = Some(165);
    assert_eq!(paced_rate_for_fg(&d, false, true, true), Some(83));

    // Resting (menu/unfocused) is never halved because FG bypasses
    assert_eq!(paced_rate_for_fg(&d, true, true, true), Some(60));
}

/// The Graphics -> Quality options screen exposes Frame Generation with
/// plain-English player text and clean `ViewModel` defaults.
#[test]
fn frame_gen_ui_options_smoke() {
    use ui::vm::ViewModel;

    let mut vm = ViewModel::default();
    assert!(!vm.frame_gen_available);
    assert!(!vm.frame_gen_failed);

    vm.frame_gen_available = true;
    vm.settings
        .insert("display.aa".into(), "fsr_quality".into());
    vm.settings.insert("display.frame_gen".into(), "off".into());

    assert!(ui::screens::open(ui::screens::graphics::GRAPHICS, &vm).is_some());
}
