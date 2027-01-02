//! The format fixtures: a save built here, from no game's data, with as
//! much of what a save holds as a code-built world can give, written to
//! `DIR` at every pin that moves a stored format (`save`, `snapshot`,
//! `pack`). The approved test `old_saves_load` loads every one on the
//! build of the day, so a bump whose old saves no longer read fails in CI
//! (docs/superpowers/specs/2026-10-28-save-migrations-design.md, 2a).

use std::sync::Arc;

use sim_core::{CraftPos, DetQuat, InternId, PartInstanceId};
use sim_world::craft::{
    AttachSlot, Attached, Contact, CraftBody, CraftPilot, CraftShot, CraftState, CraftStats,
    CraftSystems, FittedPart, RigidState, SeatState, Seats,
};

use crate::determinism::{GROUND, Run, Setup, pilot, proving_ground, proving_ground_named};
use crate::script::State;
use crate::script::party::Npc;
use crate::snapshot::Snapshot;
use crate::world::{Level, StepReason};
use crate::{Save, WorldConfig};

/// Where the fixtures are, from the workspace's root.
pub const DIR: &str = "crates/approved_tests/saves";

/// The versions of the formats a save holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Versions {
    pub save: u32,
    pub snapshot: u32,
    pub pack: u32,
}

/// This build's.
pub fn current() -> Versions {
    Versions {
        save: crate::save::VERSION,
        snapshot: crate::snapshot::VERSION,
        pack: crate::pack::VERSION,
    }
}

/// The oldest versions this build reads: a pending `breaking` bump's
/// already (`bumps/README.md`).
pub fn oldest() -> Versions {
    Versions {
        save: crate::save::OLDEST,
        snapshot: crate::snapshot::OLDEST,
        pack: crate::pack::OLDEST,
    }
}

/// The versions a fixture's file name gives (`file_name`).
pub fn versions_of(name: &str) -> Option<Versions> {
    let mut parts = name
        .strip_prefix("save-")?
        .strip_suffix(".kjkv")?
        .split('-');
    let mut next = || parts.next()?.parse().ok();
    Some(Versions {
        save: next()?,
        snapshot: next()?,
        pack: next()?,
    })
}

/// Whether a fixture of `versions` is older than this build reads.
pub fn refused(versions: Versions) -> bool {
    let oldest = oldest();
    versions.save < oldest.save
        || versions.snapshot < oldest.snapshot
        || versions.pack < oldest.pack
}

/// A fixture's file name: its three versions.
pub fn file_name(versions: Versions) -> String {
    format!(
        "save-{}-{}-{}.kjkv",
        versions.save, versions.snapshot, versions.pack
    )
}

/// The module the kitchen sink leaves behind.
const LEFT: &str = "proving_ground_left";

/// Two seats and a few wanderers keep a fixture small.
fn setup() -> Setup {
    let pinned = Setup::pinned();
    Setup {
        world: WorldConfig {
            seats: 2,
            wanderers: 4,
            ..pinned.world
        },
        ..pinned
    }
}

/// The proving ground (the level the save is in) and the kitchen sink: a
/// world that leaves the arena for a proving ground it then leaves for
/// another, stepped by the determinism run's pilot, saved, and given by
/// hand what the run leaves at its start.
pub fn kitchen_sink() -> (Level, Save) {
    let setup = setup();
    let (left, ground) = (proving_ground_named(LEFT), proving_ground());
    let mut run = Run::new(&setup);
    let mut tick = 0;
    let mut steps = |run: &mut Run, count: u64| {
        for _ in 0..count {
            tick += 1;
            run.step(&pilot(setup.pilot, tick, 2), StepReason::Authority);
        }
    };
    steps(&mut run, 200);
    run.install(&left);
    steps(&mut run, 200);
    run.install(&ground);
    let (station, fighter) = crafts();
    let station = run.world.spawn_craft(&station).expect("a free number");
    let fighter = fighter(station);
    run.world.spawn_craft(&fighter).expect("a free number");
    steps(&mut run, 200);
    let mut save = Save {
        hz: setup.rate.hz(),
        level: ground.id(),
        snapshot: run.world.snapshot(),
        script: run.world.script_state().clone(),
        stances: run.world.stance_ids(),
        power_labels: run.world.power_labels(),
        feat_labels: run.world.feat_labels(),
        mods: run.world.saved_mods(),
    };
    fill(&mut save, &ground);
    (ground, save)
}

/// A station that turns, and the fighter that is docked at it once the station
/// has its number.
fn crafts() -> (CraftState, impl Fn(crate::SimId) -> CraftState) {
    let place = |at: [f64; 3]| CraftPos::from_metres(at).expect("a place in the cell");
    let mut body = RigidState::at(place([30.0, 40.0, 50.5]), DetQuat::IDENTITY);
    (body.vel, body.spin) = ([0.25, 0.0, -0.125], [0.0, 0.0, 0.1]);
    let class = InternId::of("fixture:vehicle/station");
    let station = CraftState {
        body: Some(CraftBody::new(class, InternId::NONE, body)),
        seats: Some(Seats(vec![SeatState::default(); 2])),
        ..CraftState::default()
    };
    let fighter = move |parent| {
        let mut craft = CraftBody::new(
            InternId::of("fixture:vehicle/fighter"),
            InternId::of("fixture:handling/fighter"),
            RigidState::default(),
        );
        craft.contact = Contact::Docked(parent, 1);
        craft.control.throttle = 100;
        craft.model[0] = 7;
        craft.rails = Some(sim_core::RigidXform::by_mm([1_500, -20, 3]));
        let part = FittedPart {
            instance: PartInstanceId(5),
            hardpoint: InternId::of("engine"),
            part: InternId::of("fixture:part/engine"),
            integrity: 900,
            heat: 20,
            wait_ms: 0,
            on: true,
            hot: true,
        };
        CraftState {
            body: Some(craft),
            pilot: Some(CraftPilot {
                target: Some(crate::SimId(41)),
                mode: 1,
                until_ms: 900,
                seen_ms: 800,
                place: place([140.0, -30.0, 12.5]),
                vel: [20.0, 0.0, -3.0],
                accel: [0.5, -9.0, 4.0],
                away: place([-60.0, 10.0, 7.0]),
                error: [12, -30],
                choice: sim_world::craft::Choice::Flee,
                cargo: sim_world::craft::Cargo::Loot,
                has_called: true,
                party: true,
                stands_in: true,
                wing: Some(sim_world::craft::Wing {
                    leader: parent,
                    slot: 2,
                    formation: InternId::of("kjk.vehicles:formation/arrowhead"),
                }),
                order: sim_world::craft::Order::Hold(place([5.0, 60.0, -8.0])),
                ..CraftPilot::new(InternId::of("kjk.vehicles:pilot/regular"), 1)
            }),
            seats: Some(Seats(vec![SeatState {
                occupant: None,
                aim: [100, -200],
                fires: 1,
                lock: Some(crate::SimId(41)),
                lock_ms: 700,
                part: Some(InternId::of("engine_left")),
                busy_ms: 30,
                leaving: Some(1),
                prey: Some(crate::SimId(41)),
                error: [-6, 15],
                player: sim_world::craft::Presence::Away(400),
                crew_skill: Some(7),
                shut: Some(true),
                gunner: Some(InternId::of("kjk.vehicles:gunner/veteran")),
            }])),
            systems: Some(CraftSystems {
                parts: vec![part],
                pips: [4, 2, 4, 2],
                hull: 300,
                shields: [50, 40, 0, 0],
                shield_wait_ms: [900, 0, 0, 0],
                spent_ms: 1_250,
                felled_by: Some(crate::SimId(43)),
                crew_gone: 2,
                effects: vec![sim_world::craft::StatEffect {
                    of: crate::InternId(0x0123_4567_89ab_cdef),
                    key: 3,
                    stat: sim_core::craft::Stat::Signature,
                    by: -950,
                    until_ms: 1_700,
                }],
            }),
            stats: Some(CraftStats {
                mass_kg: 9_000.0,
                thrust: [40.0, 20.0, 10.0, 10.0, 15.0, 15.0],
                turn: [1.0, 0.5, 2.0],
                pull: [0.0, 0.125],
                top_speed: 200.0,
                boost_speed: 300.0,
                load: sim_world::craft::Load {
                    crew: 1.0625,
                    cargo_kg: 1_500.0,
                },
            }),
            attached: Some(Attached {
                parent,
                slot: AttachSlot::Dock(1),
                local: RigidState::at(place([12.0, 0.0, 1.0]), DetQuat::IDENTITY),
            }),
            // No craft has all of the parts. A list of every part shows that none is
            // left out of a snapshot.
            missile: Some(sim_world::craft::CraftMissile {
                shooter: parent,
                gun: 2,
                gunner: Some(crate::SimId(3)),
                target: Some(crate::SimId(41)),
                part: Some(InternId::of("engine_left")),
                start_ms: 640,
            }),
            helm: Some(sim_world::craft::Helm {
                course: sim_world::craft::Course::Keep {
                    to: parent,
                    side: sim_world::craft::HelmSide::Left,
                    far_m: 3_000,
                },
                speed: 120,
                is_let_go: true,
            }),
            travel: Some(sim_world::travel::Travel::Jump(sim_world::travel::Jump {
                to: InternId::of("kjk.space:body/dantooine"),
                from: InternId::of("kjk.space:system/halvane"),
                from_km: [-7, 8, 1 << 57],
                since_ms: 600,
                until_ms: 9_600,
                stages: 3,
                passed: 1,
            })),
            object: Some(sim_world::craft::SpaceObject {
                until_ms: 90_000,
                near: Some(parent),
            }),
            charts: Some(sim_world::travel::Charts(std::sync::Arc::new(charts()))),
            tow: Some(sim_world::craft::Tow {
                craft: crate::SimId(42),
            }),
            route: Some(sim_world::craft::Route {
                order: sim_world::craft::Order::Hold(place([5.0, 60.0, -8.0])),
                places: vec![place([9.0, 70.0, -8.0]), place([9.0, 80.0, -1.0])],
            }),
        }
    };
    (station, fighter)
}

/// Two sectors of a galaxy with a generator.
fn charts() -> sim_world::travel::GeneratedGalaxies {
    let made_by = sim_world::travel::MadeBy {
        generator: "kjk.space:frontier".into(),
        version: 2,
        seed: 77,
    };
    let galaxy = InternId::of("fixture:galaxy/far");
    sim_world::travel::GeneratedGalaxies {
        made_by: [("fixture:galaxy/far".into(), made_by)].into(),
        sectors: [(galaxy, [0, -1, 2]), (galaxy, [3, 0, -4])].into(),
    }
}

/// What the run leaves at its start, given by hand: plausible, not played.
fn fill(save: &mut Save, ground: &Level) {
    let snapshot = &mut save.snapshot;
    snapshot.video_effect = Some(3);
    snapshot.lost = Some(1_000);
    snapshot.in_combat = true;
    snapshot.seats_held = 3;
    snapshot.paused_by = Some(crate::Seat(1));
    snapshot.kept.push(crate::snapshot::Kept {
        seat: crate::Seat(1),
        npc: 0,
        at_ms: 500,
    });
    snapshot.absent.push(crate::snapshot::Absent {
        seat: crate::Seat(2),
        since_ms: 600,
        is: crate::snapshot::Absence::Follows,
    });
    snapshot.shots = (snapshot.crafts.iter())
        .map(|(shooter, _)| sim_world::craft::CraftShot {
            kind: InternId::of("fixture:shot/laser"),
            shooter: *shooter,
            gun: 1,
            gunner: Some(crate::SimId(41)),
            from: CraftPos::ORIGIN,
            vel: [300.0, 0.0, -20.0],
            start_ms: snapshot.time_ms,
            lag_ms: 40,
            count: 2,
        })
        .collect();
    snapshot.leading = snapshot.entities.first().map(|entity| entity.id);
    snapshot.solo = true;
    snapshot.puppets = snapshot
        .entities
        .last()
        .map(|entity| entity.id)
        .into_iter()
        .collect();
    snapshot.waiting = snapshot
        .entities
        .get(1)
        .map(|entity| entity.id)
        .into_iter()
        .collect();
    Arc::make_mut(&mut snapshot.personas).push(crate::persona::Persona {
        seat: crate::Seat(0),
        appearance: 91,
        gender: 1,
        portrait: 7,
        name: "Fixture".into(),
    });
    Arc::make_mut(&mut snapshot.spawned).push(crate::snapshot::Spawned {
        kind: crate::module::ObjectKind::Placeable,
        template: "plc_fixture".into(),
        yaw: 10.0,
        holds: vec![("g_i_credits".into(), 3)],
    });
    Arc::make_mut(&mut snapshot.progress)
        .journal
        .push(("k_fixture_quest".into(), 20));
    Arc::make_mut(&mut snapshot.progress).xp = 1_500;
    Arc::make_mut(&mut snapshot.goods).gold = 250;
    snapshot.screens.map_disabled = true;
    Arc::make_mut(&mut snapshot.standing).insert((0, 7), 50);
    snapshot.saber_rules = crate::combat::saber::SaberRules::DuelAdvanced;
    snapshot.targeted_blocks = true;
    snapshot.damage_taken = crate::combat::damage::Taken::new(50, 200);
    snapshot.cheats = crate::cheats::Cheats {
        rule: crate::cheats::Rule::All,
        used: true,
    };
    let fighter = snapshot
        .entities
        .iter_mut()
        .find_map(|entity| entity.fighter.as_mut())
        .expect("the kitchen sink has a fighter");
    fighter.stance_set = 1;
    fighter.stance_queued = Some(2);
    fighter.finisher = Some(crate::SimId(99));
    // The proving ground has no stance sets. A made-up one gives a later
    // build a save that names a set to read.
    save.stances.push(("fixture_set".into(), [7; 32]));
    // Two switchable `[sim]` mods turned on, at load indices 0 and 2.
    snapshot.active_sim_modes = vec![0, 2];
    snapshot.mode_epoch = 3;
    snapshot.pending_mode_switch = Some(crate::PendingModeSwitch {
        mod_index: 0,
        active: false,
    });
    if let Some(first_id) = snapshot.entities.first().map(|e| e.id) {
        snapshot.combat_exchanges.push(crate::CombatExchange {
            exchange_id: 1,
            kind: crate::CombatExchangeKind::SaberClash,
            attacker: first_id,
            defender: snapshot.entities.get(1).map(|e| e.id),
            swing_row: 120,
            answer_row: 121,
            attacker_grip: crate::WeaponGripStyle::SingleSaber,
            defender_grip: crate::WeaponGripStyle::SingleSaber,
            start_tick: snapshot.tick,
            start_ms: snapshot.time_ms,
            hit_ms: 450,
            duration_ms: 1500,
            flags: 2,
            bolt_style: 0,
            bolt_color: 0,
        });
        // A `ForceLeap` in the air, started by the mod at load index 2.
        snapshot.force_leaps.push(crate::ground_nav::ForceLeapArc {
            actor: first_id,
            target: snapshot.entities.get(1).map_or(first_id, |e| e.id),
            start_origin: [1.0, 2.0, 3.0],
            land_origin: [40.0, 2.0, 3.0],
            start_ms: snapshot.time_ms,
            duration_ms: 400,
            apex_units: 60.0,
            yaw_deg: 90.0,
            defender_grip: crate::WeaponGripStyle::Rifle,
            mod_index: 2,
        });
        // An active mod pause reason and world-holding conversation count, and
        // a companion set to throw grenades (`NPC_AISTYLE_GRENADE_THROWER`).
        snapshot.mod_pause = Some(crate::snapshot::ModPause {
            owner_mod: 2,
            reason_tag: 1,
        });
        snapshot.world_conversations = 3;
        snapshot.ai_styles = vec![(first_id, 4)];
        snapshot.mod_nav_goals = vec![(
            first_id,
            crate::ground_nav::NavGoalEntry {
                goal: crate::script::actions::Goal {
                    point: [128.0, -64.0, 0.0],
                    range: 32.0,
                    run: true,
                },
                target: snapshot.entities.get(1).map(|e| e.id),
                face_target: true,
                owner_mod: 2,
            },
        )];
        snapshot.mod_facing_goals = vec![(
            first_id,
            crate::ground_nav::FacingGoalEntry {
                yaw_deg: 45.0,
                owner_mod: 2,
            },
        )];
        snapshot.link_crossings = vec![(
            first_id,
            crate::walk::LinkCrossing::in_transit_arc(
                0,
                false,
                collision::nav::LinkKind::Jump,
                [16.0, 0.0, 0.0],
                [96.0, 0.0, 12.0],
                [16.0, 0.0, 0.0],
                snapshot.time_ms,
                4.0,
                &rules::DEFAULTS,
            ),
        )];
    }
    if let Some(first_id) = snapshot.entities.first().map(|e| e.id) {
        snapshot
            .mod_components
            .push(crate::components::ComponentSection {
                mod_id: "fixture-mod".into(),
                component_id: "synced".into(),
                size: crate::hooks::ComponentSize::Fixed(4),
                rows: vec![(first_id, vec![1, 2, 3, 4])],
            });
        snapshot
            .authority_components
            .push(crate::components::ComponentSection {
                mod_id: "fixture-mod".into(),
                component_id: "secret".into(),
                size: crate::hooks::ComponentSize::Variable(16),
                rows: vec![(first_id, vec![5, 6])],
            });
    }
    snapshot.mod_kv.push(crate::kv::KvSection {
        mod_id: "fixture-mod".into(),
        rng_counter: 0,
        entries: vec![("hud".into(), crate::KvValue::Int(7))],
    });
    snapshot.authority_kv.push(crate::kv::KvSection {
        mod_id: "fixture-mod".into(),
        rng_counter: 3,
        entries: vec![("secret".into(), crate::KvValue::Str("kept".into()))],
    });
    snapshot.deferred_mod_events.push(crate::DeferredModEvent {
        emitter_mod_index: 0,
        emitter_priority: 0,
        sequence: 1,
        tick: 12,
        cell: crate::CellId(2),
        actors: [Some(crate::SimId(1)), None],
        topic: "fixture.ping".into(),
        payload: vec![1, 2],
    });
    snapshot.contacts.put(sim_world::contacts::ContactList::new(
        crate::SimId(1),
        vec![sim_world::contacts::SensorContact {
            craft: crate::SimId(2),
            level: sim_world::contacts::ContactLevel::Identified,
            since_ms: 1_200,
            seen_ms: 1_500,
            scan_ms: 40,
        }],
    ));
    let mut ledger = sim_core::tables::Tables::declared(
        &Default::default(),
        &[sim_core::tables::TableSpec {
            mod_id: "fixture-mod".into(),
            name: "ledger".into(),
            key: sim_core::tables::KeyKind::Text(32),
            value: sim_core::tables::RowSize::Most(8),
            max_rows: 4,
        }],
    );
    let _ = ledger.set(0, b"spice", &[7, 0, 0, 0]);
    snapshot.mod_data = sim_world::ModData {
        tables: ledger,
        systems: vec![sim_core::systems::SystemState {
            mod_id: "fixture-mod".into(),
            job: Some(sim_core::systems::Job {
                work: sim_core::systems::Work::Skip { seconds: 60 },
                cursor: [3; 16],
                calls: 2,
            }),
            owed: 1,
            since: 10,
            cursor: [0; 16],
            skipped_s: 5,
        }],
        heard: vec![sim_world::Heard {
            cell: crate::CellId(3),
            tick: 90,
            emitter_priority: -1,
            emitter_mod_index: 2,
            sequence: 4,
            hooks: 7,
        }],
    };
    save.mods.push(crate::SavedModRecord {
        id: "fixture-mod".into(),
        version: "1.0.0".into(),
        schema_version: 1,
        digest: [0x42; 32],
    });

    let script = &mut save.script;
    script.numbers.insert("K_FIXTURE_NUMBER".into(), 7);
    script.booleans.insert("K_FIXTURE_BOOLEAN".into(), true);
    script
        .strings
        .insert("K_FIXTURE_STRING".into(), "kept".into());
    script
        .places
        .insert("K_FIXTURE_PLACE".into(), ([1.0, 2.0, 0.0], 90.0));
    script
        .place_cells
        .insert("K_FIXTURE_PLACE".into(), crate::CellId(1));
    script.location_cells.push(crate::CellId(1));
    script.unescapable.insert(GROUND.into());
    script
        .locals
        .insert((crate::LocalOwnerKey::Entity(1), 0, 3), 1);
    script
        .locals
        .insert((crate::LocalOwnerKey::Entity(1), 1, 4), 12);
    script.spawned.insert(LEFT.into());
    script.journal.push(("k_fixture_quest".into(), 20));
    script.xp.insert(crate::inventory::PARTY, 1_500);
    script.gold = 250;
    script.hints.gameplay = 4;
    script.hints.story[0] = 2;
    script.purses.insert(2, 15);
    script.components = 4;
    script.chemicals = 6;
    script.hoards.insert(2, (1, 2));
    script.transit.insert(GROUND.into(), true);
    script.kept.insert(2);
    script.heartless.insert(2);
    script.listening.insert(2);
    script.uncommandable.insert(2);
    script.orient_on_click.insert(2, false);
    script.orient_on_click.insert(3, true);
    script.lock_turn.insert(2);
    script.lock_head.insert(2);
    script.always_update.insert(2);
    script.pazaak_won = true;
    script.credits_started = true;
    script.load_from_save = true;
    script.ship_fight = Some(crate::minigame::ShipFight {
        time_ms: 1_500,
        ship: Some(crate::SimId(2)),
        hit_points: vec![Some(3_000), None],
    });
    script.mods = mods();
    script.quotes.insert(1, quotes());
    script.seen_templates.insert("g_i_datapad001".into());
    script.last_detect_ms = 2_000;
    script.next = 9;
    script.next_effect = sim_core::EffectIds::alone(3);
    script.return_button = (true, 42_000, 42_001);
    script.swung.insert(2, 1_500);
    script.rounds.insert(2, 3_000);
    script.beats.insert(2, 2_500);
    script.stealth_loss.insert(2, 2_750);
    script.galaxy.available.extend([1, 2]);
    script.galaxy.selectable.insert(1);
    script.galaxy.selected = Some(1);
    script.galaxy.current = Some(2);
    script.stealth_xp.insert(
        GROUND.into(),
        crate::script::StealthXp {
            max: 100,
            current: 60,
            loss: 10,
            enabled: true,
        },
    );
    script.locations.push(([3.0, 1.0, 0.0], 45.0));
    script.last.insert((2, 0), 1);
    script.occupants.insert(5, vec![1]);
    script.patterns.insert(2, vec![("HELP".into(), 1)]);
    script.next_item = sim_core::ItemIds::alone(5);
    script.left.insert(
        LEFT.into(),
        crate::script::Left {
            at_ms: 2_000,
            uncommandable: [3].into(),
            ..Default::default()
        },
    );
    // A companion made available by template, kept with it
    // (`Npc::template_data`): the ground's door as a creature's facts will
    // do, as only its encoding matters here. It names a portrait.
    let mut facts = ground
        .module()
        .and_then(|module| {
            module
                .placements
                .iter()
                .find_map(|placement| match placement {
                    crate::module::Placement::Own(facts) => Some(facts.clone()),
                    _ => None,
                })
        })
        .expect("the proving ground places its door");
    facts.portrait = Some(61);
    script.party.available.insert(
        0,
        Npc {
            template: "p_fixture".into(),
            object: None,
            kept: None,
            template_data: Some(crate::pack::creature_bytes(&facts).into()),
        },
    );
}

/// A craft that names `who` in every place that can name an entity. Every
/// component is written here, so that nobody forgets a new one.
fn craft_naming(who: crate::SimId) -> CraftState {
    use sim_world::craft;
    let mut body = CraftBody::new(InternId::NONE, InternId::NONE, RigidState::default());
    body.contact = Contact::TouchedDown(who);
    CraftState {
        body: Some(body),
        seats: Some(Seats(vec![SeatState {
            occupant: Some(who),
            lock: Some(who),
            prey: Some(who),
            ..SeatState::default()
        }])),
        systems: Some(CraftSystems {
            felled_by: Some(who),
            ..CraftSystems::default()
        }),
        // It names nobody, and neither do the journey and the charts.
        stats: None,
        attached: Some(Attached {
            parent: who,
            slot: AttachSlot::Interior,
            local: RigidState::default(),
        }),
        pilot: Some(CraftPilot {
            wing: Some(craft::Wing {
                leader: who,
                slot: 1,
                formation: InternId::NONE,
            }),
            order: craft::Order::Attack(who),
            planned: Some(craft::Order::Attack(who)),
            target: Some(who),
            vel: [1.0, 2.0, 3.0],
            ..CraftPilot::default()
        }),
        missile: Some(craft::CraftMissile {
            shooter: who,
            gun: 0,
            gunner: Some(who),
            target: Some(who),
            part: None,
            start_ms: 1,
        }),
        helm: Some(craft::Helm {
            course: craft::Course::Keep {
                to: who,
                side: craft::HelmSide::Front,
                far_m: 1_000,
            },
            speed: 1,
            is_let_go: false,
        }),
        travel: None,
        object: Some(craft::SpaceObject {
            until_ms: 1,
            near: Some(who),
        }),
        charts: None,
        tow: Some(craft::Tow { craft: who }),
        route: None,
    }
}

/// Puts a second player's character with the number `who` in `snapshot`, and
/// names it in every place of the tail, the goods and the progress that can
/// name an entity (`Snapshot::redacted`), and in who fights whom. `who` is above
/// every number there.
pub fn name_everywhere(snapshot: &mut Snapshot, who: crate::SimId) {
    use crate::script::dialogue::{Bark, Chosen, Conversation, PickedReply, Said};
    use crate::{Seat, ground_nav, inventory, minigame, pazaak, snapshot as shot, visuals};
    use sim_core::campaign::Owner;
    use sim_core::faction::{AgreementKind, Regard};
    use sim_world::factions::{Allegiance, Allegiances, Question};
    let (id, name) = (who.0, script_ncs::vm::ObjectId(who.0));
    let seat = Seat(1);
    let is_avatar = |entity: &&crate::EntityState| matches!(entity.kind, shot::Kind::Avatar(_));
    let mut body = *(snapshot.entities.iter().find(is_avatar)).expect("the first player's body");
    let other = body.id;
    (body.id, body.kind) = (who, shot::Kind::Avatar(seat));
    snapshot.ids = sim_world::NextId::alone(id + 1);
    snapshot.entities.push(body);

    snapshot.transition = Some(shot::Transition {
        seat,
        via: who,
        module: "next".into(),
        tag: String::new(),
    });
    snapshot.ready = Some(shot::ReadyCheck {
        module: "next".into(),
        tag: String::new(),
        via: who,
        asked_by: seat,
        ready: 0,
        since_ms: 0,
    });
    snapshot.talk.barks = vec![Bark {
        who: name,
        text: Said::StrRef(1),
        until_ms: 1,
    }];
    snapshot.talk.conversations = vec![Conversation {
        owner: name,
        pc: name,
        asker: name,
        partner: name,
        speaker: name,
        listener: name,
        asking: name,
        waits_for: name,
        dealt: name,
        listener_now: name,
        pair: (name, name),
        joined: vec![name],
        lock_turn: vec![name],
        lock_head: vec![name],
        replies: vec![0],
        chosen: Some(Chosen {
            nth: 0,
            by: name,
            from_ms: 0,
            until_ms: 1,
        }),
        ..Conversation::default()
    }];
    snapshot.talk.picked = Some(PickedReply {
        seq: 1,
        id: 0,
        dialog: String::new(),
        reply: 0,
        by: name,
    });
    snapshot.leading = Some(who);
    let run = minigame::Course {
        voices: vec![minigame::Voice {
            object: id,
            state: None,
            volume: None,
            pitch: None,
            plays: 1,
            fade: None,
        }],
        ..minigame::Course::default()
    };
    snapshot.minigame = Some(minigame::Course {
        leaving: Some(minigame::Leaving {
            run: 0,
            by: id,
            module: "next".into(),
            tag: String::new(),
            movies: Vec::new(),
            since: 0,
        }),
        runs: vec![run.clone()],
        ..run
    });
    let card = pazaak::Card::parse("+1").expect("a card of the side deck");
    let table = |player: crate::SimId, others: u32| {
        let deck = [card; pazaak::SIDE_DECK];
        let mut table =
            pazaak::Match::new(deck, Vec::new(), (0, 0), false, (String::new(), others));
        table.player = player.0;
        table.watchers = vec![others];
        table
    };
    snapshot.pazaak = vec![table(other, id), table(who, other.0)];
    let visual = |id, on, by| visuals::OnObject {
        id,
        on,
        by,
        visual: sim_world::combat::damage::Visual::BLANK,
        since: 1,
    };
    snapshot.visuals = vec![visual(1, who, other), visual(2, other, who)];
    snapshot.departing = vec![shot::Departing {
        entity: crate::EntityState {
            life_ms: None,
            ..body
        },
        left_ms: 100,
        fade_ms: 50,
    }];
    snapshot.remotes = vec![crate::remote::Remote::new(seat, body.position, 0.0)];
    snapshot.puppets = vec![who];
    snapshot.waiting = vec![who];
    let exchange = |exchange_id, attacker, defender| crate::CombatExchange {
        exchange_id,
        kind: crate::CombatExchangeKind::MeleeStrike,
        attacker,
        defender: Some(defender),
        swing_row: 0,
        answer_row: 0,
        attacker_grip: crate::WeaponGripStyle::SingleSaber,
        defender_grip: crate::WeaponGripStyle::SingleSaber,
        start_tick: snapshot.tick,
        start_ms: snapshot.time_ms,
        hit_ms: 1,
        duration_ms: 2,
        flags: 0,
        bolt_style: 0,
        bolt_color: 0,
    };
    snapshot.combat_exchanges = vec![exchange(1, who, other), exchange(2, other, who)];
    let leap = |actor, target| ground_nav::ForceLeapArc {
        actor,
        target,
        start_origin: [1.0, 2.0, 3.0],
        land_origin: body.position,
        start_ms: snapshot.time_ms,
        duration_ms: 400,
        apex_units: 60.0,
        yaw_deg: 90.0,
        defender_grip: crate::WeaponGripStyle::SingleSaber,
        mod_index: 0,
    };
    snapshot.force_leaps = vec![leap(who, other), leap(other, who)];
    snapshot.ai_styles = vec![(who, 1)];
    let goal = |target| ground_nav::NavGoalEntry {
        goal: crate::script::actions::Goal {
            point: body.position,
            range: 1.0,
            run: false,
        },
        target: Some(target),
        face_target: false,
        owner_mod: 0,
    };
    snapshot.mod_nav_goals = vec![(other, goal(who)), (who, goal(other))];
    snapshot.mod_facing_goals = vec![(
        who,
        ground_nav::FacingGoalEntry {
            yaw_deg: 45.0,
            owner_mod: 0,
        },
    )];
    snapshot.link_crossings = vec![(
        who,
        crate::walk::LinkCrossing::in_transit_arc(
            0,
            false,
            collision::nav::LinkKind::Jump,
            [16.0, 0.0, 0.0],
            [96.0, 0.0, 12.0],
            [16.0, 0.0, 0.0],
            snapshot.time_ms,
            4.0,
            &rules::DEFAULTS,
        ),
    )];
    let seat = |occupant| SeatState {
        occupant: Some(occupant),
        ..SeatState::default()
    };
    let carrier = CraftState {
        seats: Some(Seats(vec![seat(other)])),
        ..CraftState::default()
    };
    snapshot.crafts = vec![(other, craft_naming(who)), (who, carrier)];
    snapshot.shots = [(who, other), (other, who)]
        .map(|(shooter, gunner)| CraftShot {
            kind: InternId::NONE,
            shooter,
            gun: 2,
            gunner: Some(gunner),
            from: CraftPos::ORIGIN,
            vel: [1.0, 2.0, 3.0],
            start_ms: snapshot.time_ms,
            lag_ms: 250,
            count: 4,
        })
        .to_vec();

    let goods = Arc::make_mut(&mut snapshot.goods);
    let trade = |store: crate::SimId| inventory::Trade {
        store: store.0,
        terms: inventory::Terms {
            markup: 100,
            markdown: 100,
            sells: true,
            buys: true,
        },
    };
    goods.items = vec![(
        1,
        inventory::Item {
            template: "g_i_medeqpmnt01".into(),
            holder: id,
            slot: None,
            stack: 1,
            charges: 0,
            droppable: true,
            plot: false,
            identified: true,
            infinite: false,
            non_equippable: false,
            upgrades: 0,
            fitted: Vec::new(),
        },
    )];
    goods.trades = vec![(other.0, trade(who)), (id, trade(other))];
    goods.empty = vec![id];
    goods.purses = vec![(0, 60)];
    goods.offers = vec![crate::script::quotes::Offer {
        trader: 1,
        is_buying: true,
        template: "g_i_medeqpmnt01".into(),
        price: 132,
    }];
    let (one, two) = (other.0, id);
    let known = |id| Allegiance {
        id,
        group: 1,
        ..Allegiance::default()
    };
    let standing = Arc::make_mut(&mut snapshot.standing);
    standing.boardings = vec![crate::module::Boarding {
        ships: [one, two],
        crews: [vec![one], vec![two]],
    }];
    standing.allegiances = Some(Arc::new(Allegiances {
        people: vec![known(one), known(two)],
        fights: Vec::new(),
        groups: Regard::Friend,
        rivals: vec![(one, vec![two]), (two, vec![one])],
        safe: vec![two],
        outlaws: vec![one, two],
        disguised: vec![(two, 1)],
        players: vec![((one, two), Regard::Enemy)],
        asked: vec![Question {
            number: 1,
            kind: AgreementKind::Duel,
            sides: [other, who].map(Owner::Holder),
            waits_for: vec![one, two],
        }],
    }));
    let progress = Arc::make_mut(&mut snapshot.progress);
    progress.careers.insert(id, vec![(0, 1)]);
    progress.unspent.insert(id, 1);
    progress.companions.insert(id, 1);
    progress.kills.push(shot::Kill {
        dead: id,
        xp: 10,
        at_ms: 0,
    });
    progress.feedback.push(shot::Feedback {
        over: id,
        strref: 1,
        at_ms: 0,
    });
}

/// The kitchen sink `sink` as v0.25.0-rc.2 saved a game that it had loaded
/// from v0.25.0-rc.1, and the template its companion should have once that
/// save is loaded. The companion's template has a sheet, written in the
/// layout from before the Wrist Launcher's item slot, but the save is
/// written with this build's versions. rc.2 left such templates as they
/// were, then could not read them back (`migrate::save`).
pub fn resaved_companion(sink: &Save) -> (Vec<u8>, Vec<u8>) {
    let mut save = sink.clone();
    let npc = save
        .script
        .party
        .available
        .get_mut(&0)
        .expect("the kitchen sink keeps a companion");
    let bytes = npc.template_data.as_deref().expect("its template");
    let mut facts = crate::pack::creature_of(bytes, crate::wire::Versions::THIS_BUILD)
        .expect("its template reads");
    facts.sheet = Some(crate::combat::sheet::Sheet::dev_soldier());
    let before = crate::wire::Versions {
        snapshot: crate::since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05.1 - 1,
        ..crate::wire::Versions::THIS_BUILD
    };
    npc.template_data = Some(crate::pack::creature_bytes_as(&facts, before).into());
    (save.encode(), crate::pack::creature_bytes(&facts))
}

/// The module the kitchen sink left before the proving ground, kept in its
/// stash.
pub fn left() -> Level {
    proving_ground_named(LEFT)
}

/// The fields of the kitchen sink still at their start (the snapshot's
/// against a new world's, the scripts' against `State::default`).
/// Each is either not saved (it is a client's or a step's), or needs a
/// scripted or fought run to hold anything real; a sink that runs a
/// module's scripts would give them values.
pub const LEFT_AT_START: &[&str] = &[
    // The step's or the view's alone.
    "snapshot.transition",
    "snapshot.ready",
    "snapshot.departing",
    "snapshot.authority",
    // Never saved: the world makes the droids again (`crate::remote`).
    "snapshot.remotes",
    // Beside the snapshot in what keeps a cell (`crate::visitors`).
    "snapshot.visitors",
    // Need a module's sounds, a conversation, a minigame, pazaak,
    // a map, scripts' visuals.
    "snapshot.area_sound",
    "snapshot.world_fade_in",
    "snapshot.talk",
    "snapshot.minigame",
    "snapshot.pazaak",
    "snapshot.explored",
    "snapshot.visuals",
    // The scripts' running state: needs scripts run.
    "script.pending",
    "script.delayed",
    "script.bench_up",
    "script.actions",
    "script.perceived",
    "script.effects",
    "script.spell_events",
    "script.applied",
    "script.removed",
    "script.bashes",
    "script.talk",
    "script.strikes",
    "script.goals",
    "script.intents",
    "script.watch",
    "script.perception",
    "script.corpses",
    "script.encounters",
    // Items, trades, careers, traps, factions, pazaak: need a module's
    // catalog, store, classes, traps or factions.
    "script.items",
    "script.trades",
    "script.careers",
    "script.unspent",
    "script.levelling",
    "script.known",
    "script.reputation",
    "script.traps",
    "script.skill_uses",
    "script.door_mines",
    "script.factions",
    "script.pazaak",
    "script.floor",
    // Not saved (KOTOR's client keeps them).
    "script.movies",
    "script.movie_runs",
    "script.no_clicks_until",
    "script.keep_stealth",
    "script.summary_owed",
    "script.encounter_creatures",
    "script.cost_multipliers",
    "script.button_mash",
    "script.subscreen",
];

/// Which of `save`'s fields are still at their start. Every field is named
/// (no `..`), so a new one fails to build here until it is given a value
/// in `fill` or named in `LEFT_AT_START`.
pub fn left_at_start(save: &Save) -> Vec<&'static str> {
    let start = Run::new(&setup()).last;
    let blank = State::default();
    let mut out = Vec::new();
    macro_rules! check {
        ($in:literal, $now:expr, $start:expr; $($field:ident),* $(,)?) => {
            $( if $now.$field == $start.$field { out.push(concat!($in, ".", stringify!($field))); } )*
        };
    }
    let Snapshot {
        tick: _,
        time_ms: _,
        place: _,
        entities: _,
        transition: _,
        stash: _,
        area_sound: _,
        fade: _,
        world_fade_in: _,
        video_effect: _,
        talk: _,
        goods: _,
        spawned: _,
        visitors: _,
        roster: _,
        progress: _,
        personas: _,
        seats_held: _,
        lost: _,
        in_combat: _,
        paused_by: _,
        ready: _,
        kept: _,
        absent: _,
        leading: _,
        solo: _,
        minigame: _,
        pazaak: _,
        explored: _,
        visuals: _,
        departing: _,
        screens: _,
        remotes: _,
        standing: _,
        puppets: _,
        saber_rules: _,
        targeted_blocks: _,
        waiting: _,
        damage_taken: _,
        cheats: _,
        combat_exchanges: _,
        force_leaps: _,
        mod_pause: _,
        world_conversations: _,
        ai_styles: _,
        mod_nav_goals: _,
        mod_facing_goals: _,
        link_crossings: _,
        crafts: _,
        shots: _,
        shared: _,
        authority: _,
        ids: _,
        next_cell: _,
        active_sim_modes: _,
        mode_epoch: _,
        pending_mode_switch: _,
        mod_components: _,
        authority_components: _,
        mod_kv: _,
        authority_kv: _,
        deferred_mod_events: _,
        contacts: _,
        mod_data: _,
    } = &save.snapshot;
    check!("snapshot", save.snapshot, start;
        tick, time_ms, place, entities, transition, stash, area_sound, fade,
        world_fade_in, video_effect, talk, goods, spawned, visitors, roster, progress, personas,
        seats_held, lost, in_combat, paused_by, ready, kept, absent, leading, solo, minigame,
        pazaak, explored, visuals, departing, screens, remotes, standing, puppets, saber_rules,
        targeted_blocks, waiting, damage_taken, cheats, combat_exchanges, force_leaps, mod_pause, world_conversations, ai_styles, mod_nav_goals, mod_facing_goals, link_crossings, crafts, shots, shared, authority, ids, next_cell,
        active_sim_modes, mode_epoch, pending_mode_switch, mod_components, authority_components, mod_kv, authority_kv, deferred_mod_events, contacts, mod_data,
    );
    let State {
        numbers: _,
        booleans: _,
        strings: _,
        places: _,
        unescapable: _,
        left: _,
        locals: _,
        pending: _,
        delayed: _,
        next: _,
        bench_up: _,
        actions: _,
        locations: _,
        last: _,
        uncommandable: _,
        orient_on_click: _,
        lock_turn: _,
        lock_head: _,
        always_update: _,
        occupants: _,
        spawned: _,
        perceived: _,
        rounds: _,
        effects: _,
        spell_events: _,
        applied: _,
        removed: _,
        bashes: _,
        next_effect: _,
        listening: _,
        patterns: _,
        items: _,
        next_item: _,
        gold: _,
        purses: _,
        party: _,
        talk: _,
        heartless: _,
        trades: _,
        journal: _,
        xp: _,
        careers: _,
        unspent: _,
        levelling: _,
        strikes: _,
        swung: _,
        known: _,
        kept: _,
        galaxy: _,
        corpses: _,
        goals: _,
        intents: _,
        watch: _,
        reputation: _,
        traps: _,
        skill_uses: _,
        door_mines: _,
        last_detect_ms: _,
        factions: _,
        perception: _,
        stealth_xp: _,
        stealth_loss: _,
        pazaak: _,
        pazaak_won: _,
        components: _,
        chemicals: _,
        hoards: _,
        beats: _,
        transit: _,
        movies: _,
        movie_runs: _,
        no_clicks_until: _,
        keep_stealth: _,
        summary_owed: _,
        return_button: _,
        encounters: _,
        encounter_creatures: _,
        floor: _,
        cost_multipliers: _,
        button_mash: _,
        subscreen: _,
        hints: _,
        credits_started: _,
        seen_templates: _,
        seed_seen_datapads: _,
        load_from_save: _,
        place_cells: _,
        location_cells: _,
        current_cell: _,
        time_runs_on: _,
        ship_fight: _,
        mods: _,
        quotes: _,
    } = &save.script;
    check!("script", save.script, blank;
        numbers, booleans, strings, places, unescapable, left, locals, pending,
        delayed, next, bench_up, actions, locations, last, uncommandable,
        orient_on_click,
        lock_turn, lock_head, always_update, occupants, spawned, perceived, rounds, effects,
        spell_events, applied,
        removed, bashes, next_effect, listening, patterns, items, next_item,
        gold, purses, party, talk, heartless, trades, journal, xp, careers,
        unspent, levelling, strikes, swung, known, kept, galaxy, corpses, goals, intents,
        watch, reputation, traps, skill_uses, door_mines, last_detect_ms, factions,
        perception, stealth_xp, stealth_loss, pazaak, pazaak_won, components,
        chemicals, hoards, beats, transit, movies, movie_runs, no_clicks_until,
        keep_stealth, summary_owed, return_button, encounters, encounter_creatures, floor,
        cost_multipliers, button_mash, subscreen, hints, credits_started, seen_templates,
        load_from_save, ship_fight, mods, quotes,
    );
    out
}

/// The price of an item that a mod changed.
fn quotes() -> crate::script::quotes::Quotes {
    use crate::script::quotes::{Quote, Quotes};
    let quote = Quote {
        price: 132,
        at_ms: 8_000,
    };
    Quotes([((true, "g_i_medeqpmnt01".to_string()), quote)].into())
}

/// Everything that mods can add to a campaign.
fn mods() -> crate::script::mods::ModCampaign {
    use sim_core::campaign::{Belonging, Good, Leg, Owner, PurseId, Trade, credits};
    let own = Owner::Holder(crate::SimId(1));
    let guild = Owner::Faction(sim_core::InternId::of("fixture-mod:guild"));
    let money = Leg {
        from: Some(own),
        to: Some(guild),
        good: Good::Money {
            currency: credits(),
            amount: 40,
        },
    };
    let goods = Leg {
        from: Some(Owner::Holder(crate::SimId(2))),
        to: Some(own),
        good: Good::Items {
            template: "g_i_medeqpmnt01".into(),
            count: 2,
        },
    };
    let held = crate::script::mods::HeldTrade {
        mod_id: "fixture-mod".into(),
        trade: Trade {
            number: 7,
            actor: crate::SimId(1),
            legs: vec![money, goods],
        },
        until_ms: 12_000,
        reserved: crate::script::mods::Reserved {
            money: vec![(PurseId::credits_of(own), 40)],
            items: vec![crate::script::mods::ReservedItem {
                item: crate::inventory::FIRST_ITEM,
                from: Some(2),
                leg: 1,
            }],
        },
    };
    crate::script::mods::ModCampaign {
        skipped_ms: 3_600_000,
        players: [(0, crate::script::mods::Purse { own: 1, acts: 2 })].into(),
        own: crate::script::mods::Shares {
            credits: Belonging::Character,
            items: Belonging::Character,
            experience: Belonging::Group,
        },
        apart: false,
        money: [
            (PurseId::credits_of(own), 60),
            (PurseId::credits_of(guild), 0),
        ]
        .into(),
        trades: [(3, held)].into(),
        next_trade: 4,
        made: [(2, "fixture-mod".to_string())].into(),
        waits: [(
            1,
            crate::script::mods::Wait {
                seconds: 60,
                until_ms: 9_000,
            },
        )]
        .into(),
        factions: std::sync::Arc::new(factions()),
        screens: [(
            0,
            crate::script::mods::OpenScreen {
                screen: "fixture-mod:market".to_string(),
                about: Some(crate::SimId(2)),
            },
        )]
        .into(),
    }
}

/// Everything that the campaign can know about factions.
fn factions() -> crate::script::factions::FactionLedger {
    use crate::script::factions::{Asked, FactionLedger, Mark, NewFaction, Running, pair};
    use sim_core::campaign::Owner;
    use sim_core::faction::{Agreement, AgreementKind, Ends, Membership, Reputation};
    let guild = sim_core::InternId::of("fixture-mod:faction/guild");
    let wolves = sim_core::InternId::of("fixture-mod:faction/wolves");
    let (own, other) = (Owner::Holder(crate::SimId(1)), Owner::Group(2));
    let duel = Running {
        mod_id: "fixture-mod".to_string(),
        agreement: Agreement {
            number: 5,
            kind: AgreementKind::Duel,
            sides: [own, other],
            ends: Ends {
                seconds: Some(60),
                distance_mm: Some(30_000),
                health_percent: Some(20),
            },
        },
        until_ms: Some(3_700_000),
        helpers: [(3, true)].into(),
        gave_up: [6].into(),
    };
    let asked = Asked {
        running: Running {
            helpers: Default::default(),
            gave_up: Default::default(),
            ..duel.clone()
        },
        waits_for: [1, 6].into(),
        until_ms: 95_000,
    };
    let reputation = Reputation {
        fame: 300,
        infamy: 40,
    };
    let member = Membership {
        faction: guild,
        rank: 2,
    };
    let made = NewFaction {
        name: "fixture-mod:faction/wolves".to_string(),
        title: "Wolves".to_string(),
        like: guild,
        mod_id: "fixture-mod".to_string(),
    };
    let mark = Mark {
        until_ms: 90_000,
        faction: 5,
        group: Some(2),
    };
    FactionLedger {
        reputations: [((own, guild), reputation)].into(),
        faded_day: 3,
        relations: [(pair(guild, wolves), -700)].into(),
        members: [(1, vec![member])].into(),
        wanted: [((other, wolves), 250)].into(),
        agreements: [(4, duel)].into(),
        next_agreement: 5,
        groups: [(1, 2)].into(),
        made: [(wolves, made)].into(),
        marks: [((1, 2), mark)].into(),
        asked: [(3, asked)].into(),
        safe_zones: [(9, 25)].into(),
        protected: [8].into(),
        disguises: [(1, wolves)].into(),
    }
}
