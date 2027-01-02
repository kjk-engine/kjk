//! `kjk net bandwidth`: what a host's snapshots cost a client, from one of
//! its recordings (`inputs.kjkr`) replayed: every `every`th tick's snapshot
//! encoded against the one `back` ticks before it (the client's last
//! confirmation, about a round trip old), as `net::codec` sends it. The
//! cost is split by what changed: the head and tail, the entities that
//! come and go, and each changed record's field groups, a group's share
//! being the delta of the baseline's record with only that group changed
//! (`--sample`: every so many sent snapshots); the frames as sent are
//! packed (`codec::pack`), the split is of the delta unpacked. Writes
//! `facts.json`.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;

use net::codec;
use sim::combat::Fighter;
use sim::{EntityPart, EntityState, Kind, Parts, Recording, Snapshot, Stash};

use crate::sim_verbs::Installers;

/// Bytes a snapshot frame carries besides its delta: the packet header
/// and the frame header (`FrameHeader`, its hash).
const FRAME_OVERHEAD: usize = 23 + 16;

/// A record's field groups: each puts the current state's group onto the
/// baseline's entity.
type Group = (&'static str, fn(&mut EntityState, &EntityState));

fn fighter(apply: fn(&mut Fighter, &Fighter)) -> impl Fn(&mut EntityState, &EntityState) {
    move |base, now| {
        if let (Some(b), Some(n)) = (base.fighter.as_mut(), now.fighter.as_ref()) {
            apply(b, n);
        }
    }
}

const GROUPS: [Group; 15] = [
    ("place (position, velocity)", |b, n| {
        b.position = n.position;
        b.velocity = n.velocity;
    }),
    ("player state", |b, n| b.player = n.player),
    ("fighter: hp, fp, life", |b, n| {
        fighter(|b, n| {
            b.hp = n.hp;
            b.fp = n.fp;
            b.life = n.life;
        })(b, n)
    }),
    ("fighter: timers", |b, n| {
        fighter(|b, n| {
            b.weapon_wait_ms = n.weapon_wait_ms;
            b.combat_until = n.combat_until;
            b.pain_until = n.pain_until;
        })(b, n)
    }),
    ("fighter: last command", |b, n| {
        fighter(|b, n| b.last_command = n.last_command)(b, n)
    }),
    ("fighter: events", |b, n| {
        fighter(|b, n| {
            b.events = n.events;
            b.next_event = n.next_event;
        })(b, n)
    }),
    ("fighter: saber", |b, n| {
        fighter(|b, n| b.saber = n.saber)(b, n)
    }),
    ("fighter: force", |b, n| {
        fighter(|b, n| b.force = n.force)(b, n)
    }),
    ("fighter: mind", |b, n| {
        fighter(|b, n| b.mind = n.mind)(b, n)
    }),
    ("fighter: pose", |b, n| {
        fighter(|b, n| b.pose = n.pose)(b, n)
    }),
    ("fighter: trails", |b, n| {
        fighter(|b, n| b.trails = n.trails)(b, n)
    }),
    ("fighter: swing", |b, n| {
        fighter(|b, n| b.swing = n.swing)(b, n)
    }),
    ("fighter: grace", |b, n| {
        fighter(|b, n| b.grace = n.grace)(b, n)
    }),
    ("fighter: the rest", |b, n| {
        fighter(|b, n| {
            b.hand = n.hand;
            b.last_attacker = n.last_attacker;
            b.faction = n.faction;
            b.target = n.target;
            b.shooting = n.shooting;
            b.pack = n.pack;
            b.effects = n.effects;
        })(b, n)
    }),
    ("missile, object, sheet, the rest", |b, n| {
        b.missile = n.missile;
        b.object = n.object;
        b.sheet = n.sheet;
        b.life_ms = n.life_ms;
        b.going = n.going;
        b.retarget_ms = n.retarget_ms;
    }),
];

/// The delta's bytes for one record changed from `base` to `now`.
fn record_cost(base: &EntityPart, now: &EntityPart) -> usize {
    let parts = |part: &EntityPart| Parts {
        head: Vec::new(),
        entities: vec![part.clone()],
        tail: Vec::new(),
        crafts: Vec::new(),
        shots: vec![0; 2],
        tail_end: Vec::new(),
        tail_cold: Default::default(),
        mod_components: sim::components::empty_sections_bytes(),
        mod_kv: sim::kv::empty_kv_bytes(),
        authority_components: sim::components::empty_sections_bytes(),
        authority_kv: sim::kv::empty_kv_bytes(),
        deferred_mod_events: sim::kv::empty_deferred_events_bytes(),
        contacts: Parts::default().contacts,
        mod_data: Default::default(),
        stash: Stash::default(),
    };
    let mut out = Vec::new();
    codec::encode(Some(&parts(base)), &parts(now), &mut out);
    let mut same = Vec::new();
    codec::encode(Some(&parts(base)), &parts(base), &mut same);
    out.len().saturating_sub(same.len())
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Avatar(_) => "players",
        Kind::Object(sim::module::ObjectKind::Creature, _) => "creatures",
        Kind::Object(..) => "objects (doors, placeables, …)",
        Kind::Missile => "missiles",
        Kind::Craft => "vehicles and ships",
        Kind::Wanderer => "wanderers",
    }
}

pub fn bandwidth(
    discovery: &vfs::Discovery,
    file: &Path,
    (every, backs, sample): (u64, &[u64], u64),
) -> ExitCode {
    let recording = match std::fs::read(file)
        .map_err(|error| error.to_string())
        .and_then(|bytes| Recording::decode(&bytes).map_err(|error| error.to_string()))
    {
        Ok(recording) => recording,
        Err(error) => {
            eprintln!("{}: {error}", file.display());
            return ExitCode::FAILURE;
        }
    };
    let mut installers = Installers::default();
    let level = match installers.level_named(
        discovery,
        &recording.level,
        recording.start.place.as_ref(),
        recording.start.seats(),
    ) {
        Ok(level) => level,
        Err(error) => {
            eprintln!("{}: {error}", file.display());
            return ExitCode::FAILURE;
        }
    };
    let mut snapshots: Vec<Snapshot> = Vec::new();
    let played = recording.play_watched(
        &level,
        &mut |announcement| {
            installers
                .get(discovery, &announcement.game)?
                .level_for(announcement)
        },
        &mut |snapshot| snapshots.push(snapshot.clone()),
    );
    if let Err(divergence) = played {
        eprintln!(
            "{}: the replay diverged at tick {}",
            file.display(),
            divergence.tick
        );
        return ExitCode::FAILURE;
    }
    let parts: Vec<Parts> = snapshots.iter().map(Snapshot::split).collect();
    let seconds = snapshots
        .last()
        .zip(snapshots.first())
        .map_or(1.0, |(last, first)| {
            (last.time_ms - first.time_ms).max(1) as f64 / 1000.0
        });
    let entities = snapshots.last().map_or(0, |s| s.entities.len());
    outln!(
        "{}: {} snapshots ({seconds:.1} s), {entities} entities at the end; a snapshot every {every} ticks",
        file.display(),
        snapshots.len()
    );
    let mut rows = Vec::new();
    for &back in backs {
        let mut total = 0usize;
        let mut raw = 0usize;
        let mut sent = 0usize;
        let mut by_kind: BTreeMap<&str, usize> = BTreeMap::new();
        let mut by_group: BTreeMap<String, usize> = BTreeMap::new();
        let mut sampled = 0usize;
        let mut head_tail = 0usize;
        for at in (back as usize..parts.len()).step_by(every.max(1) as usize) {
            // A baseline 0 ticks back is none: a keyframe.
            let from = (back > 0).then(|| at - back as usize);
            let mut out = Vec::new();
            codec::encode(from.map(|from| &parts[from]), &parts[at], &mut out);
            raw += out.len() + FRAME_OVERHEAD;
            total += codec::pack(&out).len() + FRAME_OVERHEAD;
            sent += 1;
            if !(sent as u64).is_multiple_of(sample.max(1)) {
                continue;
            }
            sampled += 1;
            let old = from.map(|from| &snapshots[from]);
            let mut records = 0usize;
            for entity in &snapshots[at].entities {
                let record = Snapshot::record_parts(entity);
                let held = old.and_then(|old| {
                    let i = old
                        .entities
                        .binary_search_by_key(&entity.id, |e| e.id)
                        .ok()?;
                    Some(&old.entities[i])
                });
                let cost = match held {
                    Some(&held) => {
                        let was = Snapshot::record_parts(&held);
                        if was == record {
                            continue;
                        }
                        for (name, apply) in GROUPS {
                            let mut hybrid = held;
                            apply(&mut hybrid, entity);
                            let cost = record_cost(&was, &Snapshot::record_parts(&hybrid));
                            *by_group.entry(name.to_string()).or_default() += cost;
                        }
                        record_cost(&was, &record)
                    }
                    None => {
                        let len = record.hot.len() + record.cold.len();
                        *by_group
                            .entry("records new to the client".to_string())
                            .or_default() += len;
                        len
                    }
                };
                records += cost;
                *by_kind.entry(kind_name(entity.kind)).or_default() += cost;
            }
            // Per-mod component section cost (Phase 2B.4): encode each mod's
            // sections alone against the baseline's sections for that mod.
            let mut mod_comp_total = 0usize;
            let old_sections = old.map_or(&[][..], |o| o.mod_components.as_slice());
            let now_sections = snapshots[at].mod_components.as_slice();
            let mut mod_ids: Vec<&str> = old_sections
                .iter()
                .chain(now_sections.iter())
                .map(|s| s.mod_id.as_str())
                .collect();
            mod_ids.sort_unstable();
            mod_ids.dedup();
            for mod_id in mod_ids {
                let base_mod: Vec<_> = old_sections
                    .iter()
                    .filter(|s| s.mod_id == mod_id)
                    .cloned()
                    .collect();
                let now_mod: Vec<_> = now_sections
                    .iter()
                    .filter(|s| s.mod_id == mod_id)
                    .cloned()
                    .collect();
                if base_mod == now_mod {
                    continue;
                }
                let base_parts = Parts {
                    mod_components: sim::components::encode_sections_arc(&base_mod),
                    ..Parts::default()
                };
                let now_parts = Parts {
                    mod_components: sim::components::encode_sections_arc(&now_mod),
                    ..Parts::default()
                };
                let mut delta_mod = Vec::new();
                codec::encode(
                    old.map(|_| &base_parts),
                    &now_parts,
                    &mut delta_mod,
                );
                let mut same_mod = Vec::new();
                codec::encode(
                    old.map(|_| &base_parts),
                    &base_parts,
                    &mut same_mod,
                );
                let cost = delta_mod.len().saturating_sub(same_mod.len());
                mod_comp_total += cost;
                *by_group
                    .entry(format!("mod component: {mod_id}"))
                    .or_default() += cost;
                *by_kind.entry("mod components").or_default() += cost;
            }
            head_tail += out.len().saturating_sub(records + mod_comp_total);
        }
        let rate = |bytes: usize, of: usize| {
            bytes as f64 * sent as f64 / of.max(1) as f64 / seconds / 1024.0
        };
        outln!(
            "  baseline {back:>2} ticks back ({} ms): {:.1} KB/s down, {:.0} bytes a snapshot{}",
            back * 8,
            total as f64 / seconds / 1024.0,
            total as f64 / sent.max(1) as f64,
            if back == 0 { " (keyframes)" } else { "" }
        );
        outln!(
            "    the delta unpacked: {:.1} KB/s",
            raw as f64 / seconds / 1024.0
        );
        outln!("    by kind, unpacked (sampled {sampled} snapshots):");
        let mut kinds: Vec<_> = by_kind.iter().collect();
        kinds.sort_by_key(|(_, bytes)| std::cmp::Reverse(**bytes));
        for (kind, bytes) in kinds {
            outln!("      {:>6.1} KB/s  {kind}", rate(*bytes, sampled));
        }
        outln!(
            "      {:>6.1} KB/s  head, tail and the delta's framing",
            rate(head_tail, sampled)
        );
        outln!("    by field group, unpacked (each alone on the baseline's record):");
        let mut groups: Vec<_> = by_group.iter().collect();
        groups.sort_by_key(|(_, bytes)| std::cmp::Reverse(**bytes));
        for (group, bytes) in groups {
            outln!("      {:>6.1} KB/s  {group}", rate(*bytes, sampled));
        }
        rows.push(serde_json::json!({
            "back": back, "every": every, "kb_per_s": total as f64 / seconds / 1024.0,
            "unpacked_kb_per_s": raw as f64 / seconds / 1024.0,
            "bytes_per_snapshot": total as f64 / sent.max(1) as f64,
            "by_kind": by_kind.iter().map(|(k, b)| (k.to_string(), rate(*b, sampled))).collect::<BTreeMap<_, _>>(),
            "by_group": by_group.iter().map(|(k, b)| (k.to_string(), rate(*b, sampled))).collect::<BTreeMap<_, _>>(),
        }));
    }
    crate::run_files::write_facts(serde_json::json!({
        "verb": "net bandwidth",
        "file": file.display().to_string(),
        "seconds": seconds,
        "rows": rows,
    }));
    ExitCode::SUCCESS
}
