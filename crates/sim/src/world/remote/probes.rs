//! The probes of the remote droid (`kjk sim probes --only remote`).

use super::super::SimWorld;
use super::super::drivers::probes::{party_world, poke, run, scripts_of};
use crate::combat::Fighter;
use crate::combat::fighter::FighterSimExt as _;
use crate::input::Seat;
use crate::motion::MotionState;
use crate::probe::{Checks, check};
use crate::snapshot::{SimId, Snapshot};
use crate::{Guests, WorldConfig};

mod flight;
mod gate;
mod holds;
mod inert;
mod kit;

/// The checks (`kjk sim probes`; see each).
pub fn probes() -> Checks {
    let mut checks = vec![
        ("droid_for_seatless_guest", seatless()),
        ("no_droid_solo", solo()),
        ("docks_when_companion_frees", docks()),
        ("launches_where_body_was", launches()),
        ("not_saved", not_saved()),
        ("minigame_no_droid", minigame()),
        ("phantom_never_drives", phantom()),
        ("no_droid_while_companion_leads", leads()),
        ("no_droid_while_companion_down", downed()),
    ];
    checks.extend(lobby_seats());
    checks.extend(lobby_party());
    checks.extend(flight::probes());
    checks.extend(inert::probes());
    checks.extend(gate::probes());
    checks.extend(kit::probes());
    checks.extend(holds::probes());
    checks
}

/// `seats` on the proving ground, no party: the guests have no body.
fn bare(seats: u8) -> Result<SimWorld, String> {
    bare_on(seats, crate::determinism::proving_ground())
}

fn bare_on(seats: u8, level: crate::Level) -> Result<SimWorld, String> {
    let config = WorldConfig {
        seats,
        guests: Guests::Companions,
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).map_err(|why| why.to_string())?;
    settle(&mut world);
    Ok(world)
}

/// `party_world`, the fade its module loads under lifted.
fn companions(seats: u8) -> Result<(SimWorld, crate::Level, [SimId; 2]), String> {
    let (mut world, level, ids) = party_world(Guests::Companions, seats)?;
    settle(&mut world);
    Ok((world, level, ids))
}

/// Steps `world`, seat 0 alone standing, until the fade a module loads
/// under no longer covers the screen: the droids wait it out
/// (`remote::holds`).
pub(super) fn settle(world: &mut SimWorld) {
    for _ in 0..600 {
        if !run(world, &[(0, 0)]).fade.is_some_and(|fade| fade.out) {
            return;
        }
    }
}

/// `id` follows seat 0 (in the party) or no one (out of it).
fn follows(leader: Option<Seat>) -> impl Fn(&mut Fighter, &mut MotionState) {
    move |fighter: &mut Fighter, _: &mut MotionState| fighter.mind.leader = leader
}

fn droids(snapshot: &Snapshot) -> Vec<u8> {
    snapshot
        .remotes
        .iter()
        .map(|remote| remote.seat.0)
        .collect()
}

/// A guest with no party member to drive flies a droid, and has no body.
fn seatless() -> Result<String, String> {
    let mut world = bare(2)?;
    let after = run(&mut world, &[(0, 0), (1, 0)]);
    check(
        after.remote(Seat(1)).is_some() && after.body(Seat(1)).is_none(),
        format!(
            "droids {:?}, seat 1's body {:?}",
            droids(&after),
            after.body(Seat(1)).map(|e| e.id)
        ),
    )
}

/// One seat alone never makes a droid, nor seat 0 ever.
fn solo() -> Result<String, String> {
    let mut world = bare(1)?;
    let mut seen = Vec::new();
    for _ in 0..600 {
        seen.extend(droids(&run(&mut world, &[(0, 0)])));
    }
    check(seen.is_empty(), format!("droids over 600 steps {seen:?}"))
}

/// Seat 2 flies while the second companion is out of the party; it joins,
/// and seat 2 drives it that step, its droid docked.
fn docks() -> Result<String, String> {
    let (mut world, _, [_, b]) = companions(3)?;
    poke(&mut world, b, follows(None));
    scripts_of(&mut world).state.party.leave(1);
    let flying = run(&mut world, &[(0, 0), (1, 0), (2, 0)]);
    poke(&mut world, b, follows(Some(Seat(0))));
    if !scripts_of(&mut world).state.party.join(1, b.0) {
        return Err("the second companion did not join again".into());
    }
    let after = run(&mut world, &[(0, 0), (1, 0), (2, 0)]);
    let body = after.body(Seat(2)).map(|entity| entity.id);
    check(
        droids(&flying) == [2] && body == Some(b) && after.remote(Seat(2)).is_none(),
        format!(
            "droids {:?} then {:?}, seat 2's body {body:?} (the second {b:?})",
            droids(&flying),
            droids(&after)
        ),
    )
}

/// Seat 2 drives the second companion, which leaves the party: its droid
/// launches 1.5 m above where the companion stood.
fn launches() -> Result<String, String> {
    let (mut world, _, [_, b]) = companions(3)?;
    let driving = run(&mut world, &[(0, 0), (1, 0), (2, 0)]);
    if driving.body(Seat(2)).map(|entity| entity.id) != Some(b) {
        return Err("seat 2 does not drive the second companion".into());
    }
    let stood = position(&driving, b)?;
    poke(&mut world, b, follows(None));
    scripts_of(&mut world).state.party.leave(1);
    let after = run(&mut world, &[(0, 0), (1, 0), (2, 0)]);
    let at = after.remote(Seat(2)).map(|remote| remote.at);
    let near = at.is_some_and(|at| {
        let wanted = [stood[0], stood[1], stood[2] + 1.5];
        (0..3)
            .map(|i| {
                let d = at[i] - wanted[i];
                d * d
            })
            .sum::<f32>()
            .sqrt()
            <= 1.0
    });
    check(
        near,
        format!("the droid at {at:?}, the companion stood at {stood:?}"),
    )
}

/// A save holds no droid, encoded or loaded; the loaded world makes the
/// guest's again on its first step.
fn not_saved() -> Result<String, String> {
    let mut world = bare(2)?;
    let flying = run(&mut world, &[(0, 0), (1, 0)]);
    let level = crate::determinism::proving_ground();
    let save = crate::Save {
        hz: crate::TICK_HZ,
        level: level.id(),
        snapshot: flying.clone(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let decoded = crate::Save::decode(&save.encode()).map_err(|why| why.to_string())?;
    let mut loaded = save.world(&level, 2, None)?;
    let at_load = loaded.snapshot();
    let after = run(&mut loaded, &[(0, 0), (1, 0)]);
    check(
        !flying.remotes.is_empty()
            && decoded.snapshot.remotes.is_empty()
            && at_load.remotes.is_empty()
            && droids(&after) == [1],
        format!(
            "flying {:?}, saved {:?}, loaded {:?}, a step on {:?}",
            droids(&flying),
            droids(&decoded.snapshot),
            droids(&at_load),
            droids(&after)
        ),
    )
}

/// In a minigame each seat has its own run or gun: no droid.
fn minigame() -> Result<String, String> {
    let rules = crate::minigame::probes::race();
    let level = crate::determinism::proving_ground().with_minigame(rules.clone());
    let mut start = bare_on(2, level.clone())?.snapshot();
    start.minigame = Some(crate::minigame::Course::new(&rules));
    let mut world = SimWorld::from_snapshot(&start, level).map_err(|why| why.to_string())?;
    let after = run(&mut world, &[(0, 0), (1, 0)]);
    check(
        after.remotes.is_empty(),
        format!("droids {:?}", droids(&after)),
    )
}

/// The droids seen over `steps` steps of all three seats speaking.
fn droids_over(world: &mut SimWorld, steps: usize) -> Vec<u8> {
    let mut seen: Vec<u8> = (0..steps)
        .flat_map(|_| droids(&run(world, &[(0, 0), (1, 0), (2, 0)])))
        .collect();
    seen.dedup();
    seen
}

/// Seats 1 and 2's bodies, the droids seen, and the companions' ids.
type Seeded = (Vec<Option<SimId>>, Vec<u8>, [SimId; 2]);

/// A game saved alone with its two companions, hosted for three with the
/// co-op lobby's choices `seeds` (seat, party number) and only the
/// companions `party` in the party: each seat's body after the droids had
/// time to launch, the droids seen, and the companions' ids.
fn seeded(seeds: &[(u8, u8)], party: &[u8]) -> Result<Seeded, String> {
    let (mut alone, level, ids) = party_world(Guests::Avatars, 1)?;
    let mut save = crate::Save {
        hz: crate::TICK_HZ,
        level: level.id(),
        snapshot: alone.snapshot(),
        script: alone.script_state().clone(),
        stances: alone.stance_ids(),
        power_labels: alone.power_labels(),
        feat_labels: alone.feat_labels(),
        mods: alone.saved_mods(),
    };
    save.script.party.members.retain(|npc| party.contains(npc));
    let seats: Vec<(Seat, u8)> = seeds.iter().map(|&(seat, npc)| (Seat(seat), npc)).collect();
    save.seat_companions(&seats);
    let mut world = save.world(&level, 3, None)?;
    settle(&mut world);
    let seen = droids_over(&mut world, 60);
    let after = run(&mut world, &[(0, 0), (1, 0), (2, 0)]);
    let bodies = (1..3)
        .map(|seat| after.body(Seat(seat)).map(|entity| entity.id))
        .collect();
    Ok((bodies, seen, ids))
}

/// A game saved alone with its two companions and only `start` in the party,
/// loaded with the co-op lobby's party `wanted` queued (`Save::queue_party`):
/// the party as the loaded world has it after a few steps, and whether any
/// companion dropped from `start` had its creature dismissed and its state
/// kept.
fn queued(start: &[u8], wanted: &[u8]) -> Result<(crate::SimWorld, Vec<u8>, [SimId; 2]), String> {
    let (mut alone, level, ids) = party_world(Guests::Avatars, 1)?;
    let mut save = crate::Save {
        hz: crate::TICK_HZ,
        level: level.id(),
        snapshot: alone.snapshot(),
        script: alone.script_state().clone(),
        stances: alone.stance_ids(),
        power_labels: alone.power_labels(),
        feat_labels: alone.feat_labels(),
        mods: alone.saved_mods(),
    };
    for npc in 0..2u8 {
        if !start.contains(&npc) {
            save.script.party.leave(npc);
        }
    }
    save.queue_party(wanted)?;
    let mut world = save.world(&level, 3, None)?;
    settle(&mut world);
    for _ in 0..10 {
        run(&mut world, &[(0, 0)]);
    }
    let mut members = world.script_state().party.members.clone();
    members.sort_unstable();
    Ok((world, members, ids))
}

/// The party the co-op lobby queues is the party in the loaded world: no
/// chosen companion left out, no other kept in, dropped creatures dismissed
/// without stranding duplicates on re-join.
fn lobby_party() -> Checks {
    let cases: [(&'static str, &'static [u8], &'static [u8]); 3] = [
        ("lobby_party_joins_into_an_empty_party", &[], &[0, 1]),
        ("lobby_party_swaps_a_member", &[0], &[1]),
        ("lobby_party_drops_a_member", &[0, 1], &[1]),
    ];
    let mut checks: Checks = cases
        .into_iter()
        .map(|(name, start, wanted)| {
            let result = queued(start, wanted).and_then(|(mut world, members, ids)| {
                let snapshot = world.snapshot();
                let available = &world.script_state().party.available;
                let dismissed_ok = start
                    .iter()
                    .filter(|npc| !wanted.contains(npc))
                    .all(|npc| {
                        let old_gone = snapshot.get(ids[usize::from(*npc)]).is_none();
                        let slot = available.get(npc);
                        old_gone
                            && slot.is_some_and(|slot| slot.object.is_none() && slot.kept.is_some())
                    });
                check(
                    members == wanted && dismissed_ok,
                    format!(
                        "started with {start:?}, wanted {wanted:?}: the world's party {members:?}, dismissed_ok {dismissed_ok}"
                    ),
                )
            });
            (name, result)
        })
        .collect();
    checks.push((
        "lobby_party_dismisses_dropped_creature_without_duplicating",
        lobby_no_duplicate(),
    ));
    checks
}

/// Dropping companion 0 in the lobby dismisses its creature (`ids[0]`), and
/// bringing companion 0 back on a subsequent lobby load creates a single
/// creature rather than leaving the old one stranded beside it.
fn lobby_no_duplicate() -> Result<String, String> {
    let (_, level, ids) = party_world(Guests::Avatars, 1)?;
    let (mut world, _, _) = queued(&[0, 1], &[1])?;
    let mut save = crate::Save {
        hz: crate::TICK_HZ,
        level: level.id(),
        snapshot: world.snapshot(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    save.queue_party(&[0, 1])?;
    let mut reloaded = save.world(&level, 3, None)?;
    settle(&mut reloaded);
    for _ in 0..10 {
        run(&mut reloaded, &[(0, 0)]);
    }
    let snapshot = reloaded.snapshot();
    let party = &reloaded.script_state().party;
    let body = party.available.get(&0).and_then(|slot| slot.object);
    let old_gone = snapshot.get(ids[0]).is_none();
    let creatures = snapshot
        .entities
        .iter()
        .filter(|entity| {
            matches!(
                entity.kind,
                crate::snapshot::Kind::Object(crate::module::ObjectKind::Creature, _)
            )
        })
        .count();
    let one_creature = body.is_some_and(|id| snapshot.get(SimId(id)).is_some()) && creatures == 2;
    check(
        old_gone && one_creature && party.has(0),
        format!(
            "old_gone={old_gone}, creatures={creatures}, body={body:?}, members={:?}",
            party.members
        ),
    )
}

/// The co-op lobby's choices, each case a name, the seeds, the party, and
/// for seats 1 and 2 the companion (by its index in the party world) each
/// drives, then the seats that fly droids.
fn lobby_seats() -> Checks {
    type Case = (
        &'static str,
        &'static [(u8, u8)],
        &'static [u8],
        [Option<usize>; 2],
        &'static [u8],
    );
    let cases: [Case; 3] = [
        (
            "lobby_choices_drive",
            &[(1, 1), (2, 0)],
            &[0, 1],
            [Some(1), Some(0)],
            &[],
        ),
        (
            "lobby_choice_out_of_party_falls_back",
            &[(1, 5)],
            &[0, 1],
            [Some(0), Some(1)],
            &[],
        ),
        (
            "lobby_droid_without_companion",
            &[(1, 0)],
            &[0],
            [Some(0), None],
            &[2],
        ),
    ];
    cases
        .into_iter()
        .map(|(name, seeds, party, want, want_droids)| {
            let result = seeded(seeds, party).and_then(|(bodies, seen, ids)| {
                let want: Vec<Option<SimId>> = want.iter().map(|at| at.map(|at| ids[at])).collect();
                check(
                    bodies == want && seen == want_droids,
                    format!("bodies {bodies:?} (wanted {want:?}), droids {seen:?}"),
                )
            });
            (name, result)
        })
        .collect()
}

/// Three characters for three players: a companion leading the party
/// (seat 0's body, no guest's) leaves seat 2 no body, and still no droid.
fn leads() -> Result<String, String> {
    let (mut world, _, [_, b]) = companions(3)?;
    scripts_of(&mut world).state.party.leader = Some(1);
    let seen = droids_over(&mut world, 60);
    let after = run(&mut world, &[(0, 0), (1, 0), (2, 0)]);
    check(
        after.leading == Some(b) && seen.is_empty(),
        format!(
            "leading {:?}, droids over 60 steps {seen:?}, seat 2's body {:?}",
            after.leading,
            after.body(Seat(2)).map(|entity| entity.id)
        ),
    )
}

/// Seat 2's companion goes down: seat 2 keeps it, waiting for the revive,
/// and flies no droid.
fn downed() -> Result<String, String> {
    let (mut world, _, [_, b]) = companions(3)?;
    let driving = run(&mut world, &[(0, 0), (1, 0), (2, 0)]);
    if driving.body(Seat(2)).map(|entity| entity.id) != Some(b) {
        return Err("seat 2 does not drive the second companion".into());
    }
    poke(
        &mut world,
        b,
        |fighter: &mut Fighter, _: &mut MotionState| {
            fighter.fall(0);
        },
    );
    let seen = droids_over(&mut world, 60);
    let after = run(&mut world, &[(0, 0), (1, 0), (2, 0)]);
    let body = after.body(Seat(2));
    check(
        seen.is_empty() && body.is_some_and(|entity| entity.id == b),
        format!(
            "droids over 60 steps {seen:?}, seat 2's body {:?} (down {})",
            body.map(|entity| entity.id),
            body.and_then(|entity| entity.fighter)
                .is_some_and(|fighter| fighter.downed())
        ),
    )
}

fn position(snapshot: &Snapshot, id: SimId) -> Result<[f32; 3], String> {
    snapshot
        .get(id)
        .map(|entity| entity.position)
        .ok_or(format!("no {id:?}"))
}

/// A phantom seat (`SimWorld::set_phantoms`: the chain's chaos droids)
/// flies a droid with both companions free, and seat 1 still takes one.
fn phantom() -> Result<String, String> {
    let (mut world, _, ids) = companions(3)?;
    world.set_phantoms(1 << 2);
    let after = run(&mut world, &[(0, 0), (1, 0), (2, 0)]);
    let one = after.body(Seat(1)).map(|entity| entity.id);
    check(
        one.is_some_and(|id| ids.contains(&id))
            && after.body(Seat(2)).is_none()
            && droids(&after) == [2],
        format!(
            "seat 1 drives {one:?}, seat 2 {:?}, droids {:?}",
            after.body(Seat(2)).map(|entity| entity.id),
            droids(&after)
        ),
    )
}
