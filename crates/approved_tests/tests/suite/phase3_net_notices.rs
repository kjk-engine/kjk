//! Non-WASM tests for mod notice broadcast, batching, reliable control queuing,
//! shedding, epoch filtering, and lossy notice floods.

use std::sync::{Arc, Mutex};

use sim::action::Action;
use sim::hooks::Hooks;
use sim::notice::Notice;
use sim::{Command, Guests, Seat, SimWorld, StepReason, TickInput, WorldConfig, step};

struct BroadcastNoticeHook {
    pending: Arc<Mutex<Vec<sim_core::hooks::PendingModNotice>>>,
}

impl BroadcastNoticeHook {
    fn emit(pending: &Mutex<Vec<sim_core::hooks::PendingModNotice>>, tag: u16) {
        pending
            .lock()
            .unwrap()
            .push(sim_core::hooks::PendingModNotice {
                seat: None,
                tag,
                payload: vec![1, 2, 3],
            });
    }
}

impl sim_core::hooks::ComponentTick for BroadcastNoticeHook {
    fn tick_component(
        &self,
        _now_ms: u64,
        _dt_ms: u32,
        _comp_index: u16,
        _stride: u16,
        _rows: &mut [sim_core::hooks::ComponentRowMut],
        _deltas: &mut [sim_core::hooks::StatDelta],
    ) {
    }

    fn drain_notices(&self, out: &mut Vec<sim_core::hooks::PendingModNotice>) {
        out.extend(self.pending.lock().unwrap().drain(..));
    }
}

#[test]
fn broadcast_mod_notice_reaches_every_seat_without_commands() {
    approved_tests::init_stage_plugins();
    let mut world = SimWorld::new(
        WorldConfig {
            seed: 1,
            seats: 3,
            wanderers: 0,
            guests: Guests::Avatars,
            ..WorldConfig::one_seat()
        },
        approved_tests::arena(),
    )
    .unwrap();

    let pending = Arc::new(Mutex::new(Vec::new()));
    let mut hooks = Hooks::default();
    hooks
        .component_tick
        .insert(
            sim_core::hooks::HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            Box::new(BroadcastNoticeHook {
                pending: Arc::clone(&pending),
            }),
        )
        .unwrap();
    world.set_hooks(hooks);

    let drain_seats = |world: &mut SimWorld, tag: u16| -> Vec<u8> {
        world
            .take_notices()
            .into_iter()
            .filter_map(|(seat, notice)| match notice {
                Notice::Mod(m) if m.tag == tag => Some(seat.0),
                _ => None,
            })
            .collect()
    };

    // Zero seat commands: broadcast reaches seats 0, 1, and 2.
    BroadcastNoticeHook::emit(&pending, 7);
    let _ = step(
        &mut world,
        1,
        &TickInput::default(),
        8,
        StepReason::Authority,
    );
    assert_eq!(drain_seats(&mut world, 7), vec![0, 1, 2]);

    // Only seat 0 sends a command: seats 1 and 2 still receive the broadcast.
    BroadcastNoticeHook::emit(&pending, 8);
    let mut seat0_only = TickInput::default();
    seat0_only.insert(Seat(0), Command::default());
    let _ = step(&mut world, 2, &seat0_only, 8, StepReason::Authority);
    assert_eq!(drain_seats(&mut world, 8), vec![0, 1, 2]);

    // Paused tick with zero seat commands still reaches all three seats.
    let mut pause = TickInput::default();
    pause.act(Seat(0), Action::Break);
    BroadcastNoticeHook::emit(&pending, 9);
    let snap = step(&mut world, 3, &pause, 8, StepReason::Authority);
    assert_eq!(snap.paused_by, Some(Seat(0)));
    assert_eq!(drain_seats(&mut world, 9), vec![0, 1, 2]);

    // Prediction steps never emit authority mod notices.
    BroadcastNoticeHook::emit(&pending, 10);
    let _ = step(&mut world, 4, &TickInput::default(), 8, StepReason::Predict);
    assert!(world.take_notices().is_empty());
}

mod p0_1_tests {
    use net::handshake::{Credentials, Refusal};
    use net::link::{Config as LinkConfig, MAX_IN_FLIGHT};
    use net::session::msg::{InstallRequest, LevelRequest, Message};
    use net::session::server::{
        CONTROL_STALL_US, MOD_NOTICE_MAX_IN_FLIGHT, MOD_NOTICE_MAX_WINDOW_BYTES,
    };
    use net::session::{Client, ClientConfig, ClientEvent, Server, ServerConfig, ServerEvent};
    use net::{NetTime, Peer};
    use sim::notice::ModNotice;
    use sim::{Level, Seat, SimWorld, StepReason, TickInput, TickRate, WorldConfig, step};

    fn test_creds(name: &str) -> Credentials {
        Credentials {
            build: "phase3-p0-1".into(),
            rules_edition: 0,
            combat_modes: Vec::new(),
            sync_capable: false,
            games: Vec::new(),
            name: name.into(),
            reconnect: None,
            client_mods: net::handshake::ClientModsSummary::default(),
            target: Default::default(),
            player: 0,
        }
    }

    fn setup_pair(
        seats: u8,
        link_config: LinkConfig,
    ) -> (SimWorld, Level, Server, Client, Peer, Peer, Seat, u64) {
        let level = approved_tests::arena();
        let mut world = SimWorld::new(
            WorldConfig {
                seed: 7,
                seats,
                wanderers: 0,
                guests: sim::Guests::Avatars,
                ..WorldConfig::one_seat()
            },
            level.clone(),
        )
        .unwrap();
        let initial = world.snapshot();

        let host_peer = Peer::Local(0);
        let guest_peer = Peer::Local(1);
        let mut server = Server::new(
            ServerConfig {
                seats,
                rate: TickRate::default(),
                every: 2,
                link: link_config,
                load_wait_us: 30_000_000,
                secret: [0x22; 32],
                join_key: None,
                credentials: test_creds("host"),
                stances: Vec::new(),
                collision: 0,
                quorum_percent: 100,
            },
            LevelRequest::Stage(level.id()),
        );
        server.in_process(host_peer);
        server.stepped(NetTime(0), &TickInput::default(), &initial);

        let mut client = Client::connect(
            test_creds("guest"),
            host_peer,
            0x4455,
            NetTime(0),
            ClientConfig {
                link: link_config,
                rejoin_us: 0,
                ..ClientConfig::default()
            },
        )
        .unwrap();

        let mut now_us = 0u64;
        for _ in 0..24 {
            now_us += 8_000;
            let now = NetTime(now_us);
            for _ in 0..8 {
                let mut moved = false;
                while let Some((_to, pkt)) = client.poll_transmit(now) {
                    server.receive(now, guest_peer, &pkt);
                    moved = true;
                }
                while let Some((to, pkt)) = server.poll_transmit(now) {
                    if to == guest_peer {
                        client.receive(now, host_peer, &pkt);
                        moved = true;
                    }
                }
                while let Some(ev) = client.poll_event() {
                    if let ClientEvent::NeedLevel(_) = ev {
                        client.provide_level(now, Ok(level.clone()));
                        moved = true;
                    }
                }
                while server.poll_event().is_some() {}
                if !moved {
                    break;
                }
            }
            if client.seat().is_some() && client.next_tick().is_some() {
                break;
            }
        }
        let seat = client.seat().expect("guest joined");
        (
            world, level, server, client, host_peer, guest_peer, seat, now_us,
        )
    }

    #[test]
    fn batched_mod_notices_round_trip_on_wire() {
        approved_tests::init_stage_plugins();
        let notices: Vec<ModNotice> = (0..16u16)
            .map(|i| ModNotice {
                mod_index: i % 3,
                tag: 100 + i,
                payload: vec![i as u8; 64],
            })
            .collect();
        let msg = Message::ModNotices {
            tick: 12_345,
            epoch: 3,
            notices: notices.clone(),
        };
        let bytes = msg.to_bytes();
        let decoded = Message::decode(&bytes).expect("decode batched mod notices");
        assert_eq!(
            decoded,
            Message::ModNotices {
                tick: 12_345,
                epoch: 3,
                notices,
            }
        );
    }

    #[test]
    fn mod_notices_shed_at_half_window_and_count_drops_at_most_once_per_second() {
        approved_tests::init_stage_plugins();
        let (mut world, _level, mut server, _client, _host_peer, guest_peer, seat, mut now_us) =
            setup_pair(2, LinkConfig::default());

        // Stop delivering ACKs from the guest so the server's reliable window fills up.
        let mut tick = 0u64;
        let mut drop_events = Vec::new();
        for _ in 0..160 {
            tick += 1;
            now_us += 8_000;
            let now = NetTime(now_us);
            let input = TickInput::default();
            let snap = step(&mut world, tick, &input, 8, StepReason::Authority);
            for i in 0..4u16 {
                server.mod_notice(
                    seat,
                    ModNotice {
                        mod_index: 0,
                        tag: i,
                        payload: vec![0xAA; 64],
                    },
                );
            }
            server.stepped(now, &input, &snap);
            // Poll server transmits without delivering to guest so nothing is acked.
            while server.poll_transmit(now).is_some() {}
            while let Some(ev) = server.poll_event() {
                if let ServerEvent::ModNoticesDropped {
                    peer,
                    seat: ev_seat,
                    dropped,
                } = ev
                {
                    drop_events.push((now_us, peer, ev_seat, dropped));
                }
            }
        }

        let stats = server.stats();
        let conn = stats
            .connections
            .iter()
            .find(|c| c.peer == guest_peer)
            .expect("guest connection still alive");
        // Reliable window must never exceed half MAX_IN_FLIGHT from mod notices alone,
        // and the remaining batches must be counted as dropped.
        assert!(conn.link.messages_sent as usize <= MOD_NOTICE_MAX_IN_FLIGHT + 4);
        assert!(
            conn.stats.mod_notices_dropped > 0,
            "expected dropped notices once half window was reached"
        );
        // 160 ticks = 1.28 s -> at most 2 per-second drop log events.
        assert!(!drop_events.is_empty());
        assert!(
            drop_events.len() <= 2,
            "expected at most 1 drop event per second, got {}",
            drop_events.len()
        );
        for pair in drop_events.windows(2) {
            assert!(pair[1].0 - pair[0].0 >= 1_000_000);
        }
        let _ = MOD_NOTICE_MAX_WINDOW_BYTES;
    }

    #[test]
    fn control_messages_survive_full_reliable_window_and_drain_before_other_traffic() {
        approved_tests::init_stage_plugins();
        let (mut world, level, mut server, mut client, host_peer, guest_peer, seat, mut now_us) =
            setup_pair(2, LinkConfig::loopback());

        // Fill the server's reliable send window completely (MAX_IN_FLIGHT = 256)
        // with standard control messages while holding back guest ACKs.
        for i in 0..MAX_IN_FLIGHT {
            server.notice(seat, &format!("fill-{i}"));
        }
        // Queue additional control messages beyond MAX_IN_FLIGHT: none may be dropped.
        server.notice(seat, "queued-after-full-1");
        server.notice(seat, "queued-after-full-2");
        server.hold();

        let stats = server.stats();
        let conn = stats
            .connections
            .iter()
            .find(|c| c.peer == guest_peer)
            .expect("guest connection");
        assert!(
            conn.control_queued >= 3,
            "expected control messages in retry queue, got {}",
            conn.control_queued
        );

        // Also buffer a mod notice on a tick while control queue is non-empty:
        // notices must be dropped and never jump ahead of control messages.
        let snap = step(
            &mut world,
            1,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
        server.mod_notice(
            seat,
            ModNotice {
                mod_index: 0,
                tag: 99,
                payload: vec![1, 2, 3],
            },
        );
        server.flush_mod_notices(NetTime(now_us), snap.tick);
        let dropped = server
            .stats()
            .connections
            .iter()
            .find(|c| c.peer == guest_peer)
            .unwrap()
            .stats
            .mod_notices_dropped;
        assert_eq!(dropped, 1);

        // Resume the world (another control message queued behind Hold).
        server.release(NetTime(now_us));

        // Now deliver packets both ways and verify every queued control message arrives in order.
        let mut received_notices = Vec::new();
        let mut saw_held = false;
        let mut saw_resumed = false;
        for _ in 0..200 {
            now_us += 8_000;
            let now = NetTime(now_us);
            for _ in 0..16 {
                let mut moved = false;
                while let Some((to, pkt)) = server.poll_transmit(now) {
                    if to == guest_peer {
                        client.receive(now, host_peer, &pkt);
                        moved = true;
                    }
                }
                while let Some((_to, pkt)) = client.poll_transmit(now) {
                    server.receive(now, guest_peer, &pkt);
                    moved = true;
                }
                while let Some(ev) = client.poll_event() {
                    match ev {
                        ClientEvent::Notice(text) => received_notices.push(text),
                        ClientEvent::Held { .. } => saw_held = true,
                        ClientEvent::Resumed { .. } => saw_resumed = true,
                        ClientEvent::NeedLevel(_) => {
                            client.provide_level(now, Ok(level.clone()));
                        }
                        _ => {}
                    }
                }
                while server.poll_event().is_some() {}
                if !moved {
                    break;
                }
            }
            if saw_resumed {
                break;
            }
        }

        assert!(received_notices.iter().any(|t| t == "queued-after-full-1"));
        assert!(received_notices.iter().any(|t| t == "queued-after-full-2"));
        assert!(saw_held, "Hold control message was lost");
        assert!(saw_resumed, "Resume control message was lost");
        let after_stats = server.stats();
        let after = after_stats
            .connections
            .iter()
            .find(|c| c.peer == guest_peer)
            .unwrap();
        assert_eq!(after.control_queued, 0);
    }

    #[test]
    fn stalled_control_queue_drops_guest_with_clear_reason() {
        approved_tests::init_stage_plugins();
        let (_world, _level, mut server, _client, _host_peer, guest_peer, seat, mut now_us) =
            setup_pair(2, LinkConfig::default());

        // Fill window and queue one extra control message while dropping all guest ACKs.
        for i in 0..=MAX_IN_FLIGHT {
            server.notice(seat, &format!("stall-{i}"));
        }
        let start_us = now_us;
        let mut left_reason = None;
        while now_us < start_us + CONTROL_STALL_US + 500_000 {
            now_us += 100_000;
            let now = NetTime(now_us);
            while server.poll_transmit(now).is_some() {}
            while let Some(ev) = server.poll_event() {
                if let ServerEvent::Left { peer, why, .. } = ev
                    && peer == guest_peer
                {
                    left_reason = Some(why);
                }
            }
            if left_reason.is_some() {
                break;
            }
        }

        match left_reason {
            Some(Refusal::Kicked(reason)) => {
                assert!(
                    reason.contains("control"),
                    "expected clear control stall reason, got: {reason}"
                );
            }
            other => panic!("expected Kicked on stalled control queue, got {other:?}"),
        }
    }

    #[test]
    fn guest_drops_old_epoch_mod_notices_and_preserves_tick() {
        approved_tests::init_stage_plugins();
        let (mut world, level, mut server, mut client, host_peer, guest_peer, seat, mut now_us) =
            setup_pair(2, LinkConfig::loopback());

        // Step one tick in epoch 0 with a notice and deliver it.
        now_us += 8_000;
        let snap1 = step(
            &mut world,
            1,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
        server.mod_notice(
            seat,
            ModNotice {
                mod_index: 0,
                tag: 11,
                payload: vec![1],
            },
        );
        server.stepped(NetTime(now_us), &TickInput::default(), &snap1);

        // Start a real module install (transitions epoch 0 -> 1) before the guest polls events.
        let ground = approved_tests::proving_ground();
        server.installing(InstallRequest {
            game: "kjk".into(),
            module: sim::determinism::GROUND.into(),
            arrival: String::new(),
            seats: 2,
            players: 2,
        });
        let after_install = world
            .install(ground.clone(), None)
            .expect("install proving ground");
        let ann = sim::Announcement::new(&ground, None, &after_install)
            .expect("proving ground announcement");
        server.installed(NetTime(now_us), ann, &after_install);
        server.can_step(NetTime(now_us));

        // Pump everything to the guest WITHOUT polling client events between epoch 0 and epoch 1:
        // the epoch-0 notice arrives right before Installed(epoch=1), so the epoch change must purge it.
        let mut got_batches = Vec::new();
        for _ in 0..30 {
            now_us += 8_000;
            let now = NetTime(now_us);
            while let Some((to, pkt)) = server.poll_transmit(now) {
                if to == guest_peer {
                    client.receive(now, host_peer, &pkt);
                }
            }
            while let Some((_to, pkt)) = client.poll_transmit(now) {
                server.receive(now, guest_peer, &pkt);
            }
        }
        while let Some(ev) = client.poll_event() {
            match ev {
                ClientEvent::Installing(_) => {
                    client.provide_level(NetTime(now_us), Ok(ground.clone()));
                }
                ClientEvent::ModNotices {
                    tick,
                    epoch,
                    notices,
                } => got_batches.push((tick, epoch, notices)),
                _ => {}
            }
        }
        let _ = level;
        assert!(
            got_batches.is_empty(),
            "old-epoch notices must be dropped on epoch change, got {got_batches:?}"
        );
        assert_eq!(client.stats().other_epoch_notices, 1);

        // Finish committing epoch 1 and resume, then send a tick-2 notice in epoch 1.
        for _ in 0..20 {
            now_us += 8_000;
            let now = NetTime(now_us);
            server.can_step(now);
            while let Some((to, pkt)) = server.poll_transmit(now) {
                if to == guest_peer {
                    client.receive(now, host_peer, &pkt);
                }
            }
            while let Some((_to, pkt)) = client.poll_transmit(now) {
                server.receive(now, guest_peer, &pkt);
            }
            while client.poll_event().is_some() {}
        }

        now_us += 8_000;
        let snap2 = step(
            &mut world,
            2,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
        server.mod_notice(
            seat,
            ModNotice {
                mod_index: 0,
                tag: 22,
                payload: vec![2],
            },
        );
        server.stepped(NetTime(now_us), &TickInput::default(), &snap2);

        for _ in 0..20 {
            now_us += 8_000;
            let now = NetTime(now_us);
            while let Some((to, pkt)) = server.poll_transmit(now) {
                if to == guest_peer {
                    client.receive(now, host_peer, &pkt);
                }
            }
            while let Some((_to, pkt)) = client.poll_transmit(now) {
                server.receive(now, guest_peer, &pkt);
            }
            while let Some(ev) = client.poll_event() {
                if let ClientEvent::ModNotices {
                    tick,
                    epoch,
                    notices,
                } = ev
                {
                    got_batches.push((tick, epoch, notices));
                }
            }
        }
        assert_eq!(got_batches.len(), 1);
        assert_eq!(got_batches[0].0, 2);
        assert_eq!(got_batches[0].1, 1);
        assert_eq!(got_batches[0].2[0].tag, 22);
    }

    #[test]
    fn notice_byte_warning_does_not_sum_across_seats_or_ticks() {
        approved_tests::init_stage_plugins();
        let (mut world, _level, mut server, _client, _host_peer, _guest_peer, _seat, mut now_us) =
            setup_pair(3, LinkConfig::loopback());

        // Send 500 bytes to each of 3 seats across 10 consecutive ticks.
        // Summed across seats (1500 B) or across ticks (5000 B) this would exceed
        // MOD_COMPONENT_FRAME_WARN_BYTES (1024 B), but per-seat per-tick is 500 B.
        let mut warnings = Vec::new();
        for tick in 1..=10u64 {
            now_us += 8_000;
            let now = NetTime(now_us);
            let snap = step(
                &mut world,
                tick,
                &TickInput::default(),
                8,
                StepReason::Authority,
            );
            for s in 0..3u8 {
                server.mod_notice(
                    Seat(s),
                    ModNotice {
                        mod_index: 0,
                        tag: 1,
                        payload: vec![0x33; 250],
                    },
                );
                server.mod_notice(
                    Seat(s),
                    ModNotice {
                        mod_index: 0,
                        tag: 2,
                        payload: vec![0x44; 250],
                    },
                );
            }
            server.stepped(now, &TickInput::default(), &snap);
            while let Some(ev) = server.poll_event() {
                if let ServerEvent::ModComponentBudget { .. } = ev {
                    warnings.push(ev);
                }
            }
        }
        assert!(
            warnings.is_empty(),
            "500 B per seat per tick must not trigger the 1024 B warning, got {warnings:?}"
        );

        // Now send 1100 bytes to one seat in one tick: warning must fire once.
        now_us += 8_000;
        let now = NetTime(now_us);
        let snap = step(
            &mut world,
            11,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
        for i in 0..5u16 {
            server.mod_notice(
                Seat(0),
                ModNotice {
                    mod_index: 0,
                    tag: i,
                    payload: vec![0x55; 220],
                },
            );
        }
        server.stepped(now, &TickInput::default(), &snap);
        while let Some(ev) = server.poll_event() {
            if let ServerEvent::ModComponentBudget { .. } = ev {
                warnings.push(ev);
            }
        }
        assert_eq!(warnings.len(), 1);
    }

    #[cfg(feature = "rig")]
    #[test]
    fn incoming_mod_notices_delivers_on_matching_tick_and_drops_old_epoch() {
        approved_tests::init_stage_plugins();
        let mut queue = kjk_game::view_mods::IncomingModNotices::default();
        queue.set_epoch(1);
        // Old-epoch batch is rejected immediately.
        queue.push_batch(kjk_game::view_mods::ModNoticeBatch {
            tick: 10,
            epoch: 0,
            notices: vec![ModNotice {
                mod_index: 0,
                tag: 1,
                payload: vec![1],
            }],
        });
        assert!(queue.is_empty());

        // Current-epoch batches for ticks 10 and 15.
        queue.push_batch(kjk_game::view_mods::ModNoticeBatch {
            tick: 10,
            epoch: 1,
            notices: vec![ModNotice {
                mod_index: 0,
                tag: 10,
                payload: vec![10],
            }],
        });
        queue.push_batch(kjk_game::view_mods::ModNoticeBatch {
            tick: 15,
            epoch: 1,
            notices: vec![ModNotice {
                mod_index: 0,
                tag: 15,
                payload: vec![15],
            }],
        });

        // Before tick 10: nothing is released yet.
        assert!(queue.drain_through(9).is_empty());
        // At tick 10: tick-10 notice is released, tick-15 stays queued.
        let at_10 = queue.drain_through(10);
        assert_eq!(at_10.len(), 1);
        assert_eq!(at_10[0].tag, 10);
        assert!(!queue.is_empty());

        // Epoch advances to 2 before tick 15: queued epoch-1 notice is dropped.
        queue.set_epoch(2);
        assert!(queue.drain_through(20).is_empty());
    }

    #[test]
    fn loopback_notice_flood_survives_module_change_over_lossy_link() {
        approved_tests::init_stage_plugins();
        use net::io::SimNet;
        use net::netem::Conditions;
        use sim::Command;

        let mut net = SimNet::new(0x5eed_1111);
        let host_peer = net.endpoint();
        let guest_peer = net.endpoint();
        // ~150 ms round-trip (75 ms each way), 2% packet loss, mild jitter and burst.
        let conditions = Conditions {
            delay_us: 75_000,
            jitter_us: 5_000,
            loss_ppm: 20_000,
            burst_milli: 1500,
            ..Conditions::default()
        };
        net.set_link(host_peer, guest_peer, conditions);

        let start_level = approved_tests::arena();
        let ground = approved_tests::proving_ground();
        let mut world = SimWorld::new(
            WorldConfig {
                seed: 17,
                seats: 2,
                wanderers: 0,
                guests: sim::Guests::Avatars,
                ..WorldConfig::one_seat()
            },
            start_level.clone(),
        )
        .unwrap();
        let rate = TickRate::default();
        let mut last = world.snapshot();

        let mut server = Server::new(
            ServerConfig {
                seats: 2,
                rate,
                every: 2,
                link: LinkConfig::default(),
                load_wait_us: 30_000_000,
                secret: [0x51; 32],
                join_key: None,
                credentials: test_creds("host"),
                stances: Vec::new(),
                collision: 0,
                quorum_percent: 100,
            },
            LevelRequest::Stage(start_level.id()),
        );
        server.in_process(host_peer);
        server.stepped(NetTime(0), &TickInput::default(), &last);

        let mut client = Client::connect(
            test_creds("guest"),
            host_peer,
            0x9191,
            NetTime(0),
            ClientConfig {
                link: LinkConfig::default(),
                rejoin_us: 0,
                ..ClientConfig::default()
            },
        )
        .unwrap();

        let mut now_us = 0u64;
        let step_us = 4_000u64; // 4 ms pump steps (two per 8 ms sim tick)

        // Let the guest join and finish initial load over the 150 ms RTT lossy link.
        while now_us < 5_000_000 {
            now_us += step_us;
            let now = NetTime(now_us);
            net.advance_to(now);
            while let Some(d) = net.recv(host_peer) {
                server.receive(d.at, d.from, &d.bytes);
            }
            while let Some(d) = net.recv(guest_peer) {
                client.receive(d.at, d.from, &d.bytes);
            }
            while let Some(ev) = client.poll_event() {
                if let ClientEvent::NeedLevel(_) = ev {
                    client.provide_level(now, Ok(start_level.clone()));
                }
            }
            while server.poll_event().is_some() {}
            while let Some((to, pkt)) = server.poll_transmit(now) {
                net.send(host_peer, to, &pkt);
            }
            while let Some((to, pkt)) = client.poll_transmit(now) {
                net.send(guest_peer, to, &pkt);
            }
            if client.seat().is_some() && client.next_tick().is_some() {
                break;
            }
        }
        let guest_seat = client.seat().expect("guest joined over lossy link");

        // Run a 10-second flood at 125 Hz (16 notices per seat per tick) with a module
        // change at the 5-second mark.
        let flood_start_us = now_us;
        let install_at_us = flood_start_us + 5_000_000;
        let flood_end_us = flood_start_us + 10_000_000;

        enum Phase {
            Stepping { next_tick_us: u64 },
            Planning { due_us: u64 },
            Waiting,
        }
        let mut phase = Phase::Stepping {
            next_tick_us: flood_start_us + 8_000,
        };
        let mut host_epoch = 0u16;
        let mut did_install = false;
        let mut host_ticks_flooded = 0u64;

        let mut guest_saw_installing = false;
        let mut guest_installed_epoch1 = false;
        let mut guest_resumed_epoch1 = false;
        let mut guest_ended: Option<String> = None;
        let mut epoch0_batches = 0u64;
        let mut epoch1_batches = 0u64;
        let mut stale_epoch_after_install = 0u64;
        let mut epoch1_client_ticks = 0u64;

        while now_us < flood_end_us {
            now_us += step_us;
            let now = NetTime(now_us);
            net.advance_to(now);

            while let Some(d) = net.recv(host_peer) {
                server.receive(d.at, d.from, &d.bytes);
            }
            while let Some(d) = net.recv(guest_peer) {
                client.receive(d.at, d.from, &d.bytes);
            }

            match phase {
                Phase::Stepping { next_tick_us } if now_us >= next_tick_us => {
                    let tick = last.tick + 1;
                    let input = server.commands_for(tick);
                    last = step(
                        &mut world,
                        tick,
                        &input,
                        rate.msec(tick),
                        StepReason::Authority,
                    );
                    // Flood 16 notices per seat per tick (64 B payload each = 1024 B/seat/tick).
                    for seat_idx in 0..2u8 {
                        for n in 0..16u16 {
                            server.mod_notice(
                                Seat(seat_idx),
                                ModNotice {
                                    mod_index: 0,
                                    tag: (host_epoch << 8) | n,
                                    payload: vec![(tick & 0xFF) as u8; 64],
                                },
                            );
                        }
                    }
                    server.stepped(now, &input, &last);
                    host_ticks_flooded += 1;

                    if !did_install && now_us >= install_at_us {
                        did_install = true;
                        server.installing(InstallRequest {
                            game: "kjk".into(),
                            module: sim::determinism::GROUND.into(),
                            arrival: String::new(),
                            seats: 2,
                            players: 2,
                        });
                        phase = Phase::Planning {
                            due_us: now_us + 40_000,
                        };
                    } else {
                        phase = Phase::Stepping {
                            next_tick_us: next_tick_us + u64::from(rate.msec(tick + 1)) * 1000,
                        };
                    }
                }
                Phase::Planning { due_us } if now_us >= due_us => {
                    let after = world
                        .install(ground.clone(), None)
                        .expect("host installs proving ground");
                    let announcement = sim::Announcement::new(&ground, None, &after)
                        .expect("proving ground announcement");
                    host_epoch = 1;
                    last = after;
                    server.installed(now, announcement, &last);
                    phase = Phase::Waiting;
                }
                Phase::Waiting if server.can_step(now) => {
                    phase = Phase::Stepping {
                        next_tick_us: now_us + u64::from(rate.msec(last.tick + 1)) * 1000,
                    };
                }
                _ => {}
            }

            while let Some(ev) = server.poll_event() {
                if let ServerEvent::Left { peer, why, .. } = ev
                    && peer == guest_peer
                {
                    panic!("guest {guest_seat:?} disconnected during flood: {why}");
                }
            }

            while let Some(ev) = client.poll_event() {
                match ev {
                    ClientEvent::Installing(_) => {
                        guest_saw_installing = true;
                        client.provide_level(now, Ok(ground.clone()));
                    }
                    ClientEvent::Installed { epoch, agreed } => {
                        assert!(agreed, "guest install disagreed on epoch {epoch}");
                        if epoch == 1 {
                            guest_installed_epoch1 = true;
                        }
                    }
                    ClientEvent::Resumed { .. } | ClientEvent::Playing { .. } => {
                        if guest_installed_epoch1 {
                            guest_resumed_epoch1 = true;
                        }
                    }
                    ClientEvent::ModNotices { epoch, notices, .. } => {
                        assert!(!notices.is_empty());
                        assert!(notices.len() <= 16);
                        if guest_installed_epoch1 {
                            if epoch == 1 {
                                epoch1_batches += 1;
                            } else {
                                stale_epoch_after_install += 1;
                            }
                        } else if epoch == 0 {
                            epoch0_batches += 1;
                        }
                    }
                    ClientEvent::Ended(why) => {
                        guest_ended = Some(why.to_string());
                    }
                    _ => {}
                }
            }

            // Step client prediction / command stream on its own frame clock (16 ms frames).
            if now_us.is_multiple_of(16_000)
                && let Some(frame) = client.frame(now, Command::default())
                && guest_installed_epoch1
                && frame.predicted.current().tick > 0
            {
                epoch1_client_ticks += 1;
            }

            while let Some((to, pkt)) = server.poll_transmit(now) {
                net.send(host_peer, to, &pkt);
            }
            while let Some((to, pkt)) = client.poll_transmit(now) {
                net.send(guest_peer, to, &pkt);
            }
        }

        assert_eq!(guest_ended, None, "guest must stay connected through flood");
        assert!(
            host_ticks_flooded >= 1000,
            "expected ~1200 flooded ticks, got {host_ticks_flooded}"
        );
        assert!(
            guest_saw_installing,
            "guest must receive Installing control message"
        );
        assert!(
            guest_installed_epoch1,
            "guest must reach and commit epoch 1 during notice flood"
        );
        assert!(
            guest_resumed_epoch1,
            "guest must resume in epoch 1 after install"
        );
        assert!(
            epoch0_batches >= 100,
            "expected steady epoch-0 notice batches before install, got {epoch0_batches}"
        );
        assert!(
            epoch1_batches >= 100,
            "expected steady epoch-1 notice batches after install, got {epoch1_batches}"
        );
        assert_eq!(
            stale_epoch_after_install, 0,
            "no epoch-0 notice may leak after epoch 1 install"
        );
        assert!(
            epoch1_client_ticks > 0,
            "guest must advance ticks in the new module"
        );

        let host_to_guest = net
            .path_stats(host_peer, guest_peer)
            .expect("host->guest path stats");
        assert!(
            host_to_guest.lost > 0,
            "lossy link should have dropped datagrams during the 10 s flood"
        );
        let server_stats = server.stats();
        let conn = server_stats
            .connections
            .iter()
            .find(|c| c.peer == guest_peer)
            .expect("guest connection still active");
        assert_eq!(
            conn.control_queued, 0,
            "all reliable control messages must have drained"
        );
    }
}

#[test]
fn notice_trailer_round_trips_and_ignores_zeroed_buffers() {
    approved_tests::init_stage_plugins();
    use sim::hooks::wasm::{NOTICE_SEAT_BROADCAST, parse_notice_trailer, write_notice_trailer};

    let mut zeroed = [0u8; 256];
    let mut seen = Vec::new();
    parse_notice_trailer(&zeroed, |seat, tag, payload| {
        seen.push((seat, tag, payload.to_vec()));
    });
    assert!(seen.is_empty());

    let written = write_notice_trailer(
        &mut zeroed,
        &[
            (0, 42, b"bleed-hit".as_slice()),
            (NOTICE_SEAT_BROADCAST, 99, b"pulse".as_slice()),
        ],
    );
    assert!(written > 0);
    parse_notice_trailer(&zeroed, |seat, tag, payload| {
        seen.push((seat, tag, payload.to_vec()));
    });
    assert_eq!(
        seen,
        vec![
            (0, 42, b"bleed-hit".to_vec()),
            (NOTICE_SEAT_BROADCAST, 99, b"pulse".to_vec()),
        ]
    );
}

#[test]
fn mod_notice_sink_enforces_payload_per_mod_and_per_seat_caps() {
    approved_tests::init_stage_plugins();
    use sim::Seat;
    use sim::hooks::ModNoticeSink;
    use sim::hooks::wasm::{
        MAX_MOD_NOTICE_BYTES_PER_MOD_TICK, MAX_MOD_NOTICE_BYTES_PER_SEAT_TICK,
        MAX_MOD_NOTICE_PAYLOAD, MAX_MOD_NOTICES_PER_MOD_TICK, MAX_MOD_NOTICES_PER_SEAT_TICK,
    };

    let mut sink = ModNoticeSink::new();

    // 1. Oversized payload (> 256 B) is dropped.
    assert!(!sink.push(
        Some(Seat(0)),
        0,
        1,
        vec![0xAA; MAX_MOD_NOTICE_PAYLOAD + 1],
        2
    ));
    assert_eq!(sink.dropped(), 1);

    // 2. Per-mod byte cap (512 B): 2 * 256 B succeed, 3rd (1 B) dropped.
    assert!(sink.push(Some(Seat(0)), 0, 1, vec![1; 256], 2));
    assert!(sink.push(Some(Seat(0)), 0, 2, vec![2; 256], 2));
    assert!(!sink.push(Some(Seat(0)), 0, 3, vec![3; 1], 2));
    let drained = sink.drain();
    assert_eq!(drained.len(), 2);

    // 3. Per-mod count cap (8): 8 tiny notices succeed, 9th dropped.
    for i in 0..MAX_MOD_NOTICES_PER_MOD_TICK {
        assert!(sink.push(Some(Seat(0)), 1, i as u16, vec![0; 4], 2));
    }
    assert!(!sink.push(Some(Seat(0)), 1, 99, vec![0; 4], 2));
    assert_eq!(sink.drain().len(), MAX_MOD_NOTICES_PER_MOD_TICK);

    // 4. Per-seat byte cap (1,024 B) across 3 different mods (each <= 512 B):
    // Mod 0 sends 512 B, Mod 1 sends 512 B -> seat 0 hits 1,024 B, Mod 2 is dropped.
    assert!(sink.push(Some(Seat(0)), 0, 1, vec![1; 256], 2));
    assert!(sink.push(Some(Seat(0)), 0, 2, vec![1; 256], 2));
    assert!(sink.push(Some(Seat(0)), 1, 1, vec![2; 256], 2));
    assert!(sink.push(Some(Seat(0)), 1, 2, vec![2; 256], 2));
    assert!(!sink.push(Some(Seat(0)), 2, 1, vec![3; 1], 2));
    assert_eq!(
        sink.drain()
            .iter()
            .map(|(_, n)| n.payload.len())
            .sum::<usize>(),
        MAX_MOD_NOTICE_BYTES_PER_SEAT_TICK
    );

    // 5. Per-seat count cap (16) across 3 mods:
    for m in 0..2u16 {
        for i in 0..8u16 {
            assert!(sink.push(Some(Seat(0)), m, i, vec![0; 2], 2));
        }
    }
    assert!(!sink.push(Some(Seat(0)), 2, 0, vec![0; 2], 2));
    assert_eq!(sink.drain().len(), MAX_MOD_NOTICES_PER_SEAT_TICK);
    let _ = MAX_MOD_NOTICE_BYTES_PER_MOD_TICK;
}

#[test]
fn mod_notices_deliver_over_reliable_stream_under_sustained_load() {
    approved_tests::init_stage_plugins();
    use net::handshake::Credentials;
    use net::link::Config as LinkConfig;
    use net::session::{Client, ClientConfig, ClientEvent, LevelRequest, Server, ServerConfig};
    use net::{NetTime, Peer};
    use sim::notice::ModNotice;
    use sim::{Level, SimWorld, TickInput, TickRate, WorldConfig};

    let level = approved_tests::arena();
    let mut world = SimWorld::new(
        WorldConfig {
            seed: 42,
            seats: 2,
            wanderers: 0,
            spawn: [0.0; 3],
            yaw: 0.0,
            sheet: sim::combat::Sheet::commoner(),
            guests: sim::Guests::Avatars,
        },
        level.clone(),
    )
    .unwrap();
    let initial = world.snapshot();

    let creds = |name: &str| Credentials {
        build: "phase3-notice-test".into(),
        rules_edition: 0,
        combat_modes: Vec::new(),
        sync_capable: false,
        games: Vec::new(),
        name: name.into(),
        reconnect: None,
        client_mods: net::handshake::ClientModsSummary::default(),
        target: Default::default(),
        player: 0,
    };

    let host_peer = Peer::Local(0);
    let guest_peer = Peer::Local(1);
    let mut server = Server::new(
        ServerConfig {
            seats: 2,
            rate: TickRate::default(),
            every: 2,
            link: LinkConfig::loopback(),
            load_wait_us: 30_000_000,
            secret: [0x11; 32],
            join_key: None,
            credentials: creds("host"),
            stances: Vec::new(),
            collision: 0,
            quorum_percent: 100,
        },
        LevelRequest::Stage(level.id()),
    );
    server.in_process(host_peer);
    server.stepped(NetTime(0), &TickInput::default(), &initial);

    let mut client = Client::connect(
        creds("guest"),
        host_peer,
        0x1234,
        NetTime(0),
        ClientConfig {
            link: LinkConfig::loopback(),
            audit: false,
            keep: false,
            rejoin_us: 30_000_000,
            key: None,
            nonce_key: [3; 32],
            rebuild_beside: false,
            ..ClientConfig::default()
        },
    )
    .unwrap();

    let pump = |now: NetTime,
                server: &mut Server,
                client: &mut Client,
                level: &Level,
                received: &mut Vec<ModNotice>,
                text_notices: &mut Vec<String>| {
        for _ in 0..8 {
            let mut moved = false;
            while let Some((_to, pkt)) = client.poll_transmit(now) {
                server.receive(now, guest_peer, &pkt);
                moved = true;
            }
            while let Some((to, pkt)) = server.poll_transmit(now) {
                if to == guest_peer {
                    client.receive(now, host_peer, &pkt);
                    moved = true;
                }
            }
            while let Some(ev) = client.poll_event() {
                match ev {
                    ClientEvent::NeedLevel(_) => {
                        client.provide_level(now, Ok(level.clone()));
                        moved = true;
                    }
                    ClientEvent::ModNotices { notices, .. } => received.extend(notices),
                    ClientEvent::Notice(t) => text_notices.push(t),
                    _ => {}
                }
            }
            while server.poll_event().is_some() {}
            if !moved {
                break;
            }
        }
    };

    let mut received = Vec::new();
    let mut text_notices = Vec::new();
    let mut now_us = 0u64;

    for _ in 0..20 {
        now_us += 8_000;
        pump(
            NetTime(now_us),
            &mut server,
            &mut client,
            &level,
            &mut received,
            &mut text_notices,
        );
        if client.seat().is_some() {
            break;
        }
    }
    let seat = client.seat().expect("guest joined");

    let expected_ticks = 60usize;
    for tick in 1..=expected_ticks {
        now_us += 8_000;
        let input = TickInput::default();
        let snap = sim::step(
            &mut world,
            tick as u64,
            &input,
            8,
            sim::StepReason::Authority,
        );
        server.mod_notice(
            seat,
            ModNotice {
                mod_index: 0,
                tag: tick as u16,
                payload: vec![(tick & 0xFF) as u8; 256],
            },
        );
        server.mod_notice(
            seat,
            ModNotice {
                mod_index: 0,
                tag: (tick + 1000) as u16,
                payload: vec![0x55; 256],
            },
        );
        if tick == 30 {
            server.notice(seat, "reliable-ping");
        }
        server.stepped(NetTime(now_us), &input, &snap);
        pump(
            NetTime(now_us),
            &mut server,
            &mut client,
            &level,
            &mut received,
            &mut text_notices,
        );
    }

    for _ in 0..30 {
        now_us += 8_000;
        pump(
            NetTime(now_us),
            &mut server,
            &mut client,
            &level,
            &mut received,
            &mut text_notices,
        );
    }

    assert_eq!(received.len(), expected_ticks * 2);
    assert_eq!(received[0].tag, 1);
    assert_eq!(received[0].payload.len(), 256);
    assert_eq!(text_notices, vec!["reliable-ping".to_string()]);
}
