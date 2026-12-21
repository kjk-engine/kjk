//! Probes of the feat attacks' trigger (`specials::pull`), for the cases
//! the proving ground's player cannot make: a mind that drops its hold, and
//! a Sniper Shot that costs nothing.

use sim_world::combat::sheet::Blaster;
use sim_world::combat::weapons;

use super::specials::{self, Shooting, Shot, Special, Trigger};

const MSEC: u32 = 8;
const STEADY_MS: u64 = rules::feats::specials::sniper_shot::STEADY_MS[0];

fn check(ok: bool, detail: String) -> Result<String, String> {
    if ok { Ok(detail) } else { Err(detail) }
}

pub fn probes() -> Vec<(&'static str, Result<String, String>)> {
    vec![
        ("dropped_hold_fires_nothing", dropped_hold()),
        ("free_sniper_shot_keeps_pace", free_shot()),
    ]
}

/// [Feat attack] held with `blaster` for `held_ms` and let go, then left for
/// a second: every shot fired. A Sniper Shot costs `cost` of a full bar.
fn held(blaster: Blaster, held_ms: u64, cost: i32, tap_fires: bool) -> Vec<Shot> {
    let (mut shooting, mut timer, mut pool) = (Shooting::default(), 0, 10_000);
    let refire_ms = weapons::primary(blaster).refire_ms;
    let mut shots = Vec::new();
    let from = 1000;
    for now in (from..from + held_ms + 1000).step_by(MSEC as usize) {
        let trigger = Trigger {
            attack: false,
            alt: now < from + held_ms,
            now,
            msec: MSEC,
            refire_ms,
            pace_ms: weapons::pace_ms_with_rules(blaster, &rules::DEFAULTS),
            tap_fires,
        };
        shots.extend(specials::pull(
            &mut shooting,
            &mut timer,
            &mut pool,
            Some(Special::SniperShot(1)),
            cost,
            trigger,
        ));
    }
    shots
}

/// A Sniper Shot let go half-way through its steadying. A player's release
/// fires one plain shot. A mind's, and a player's whose keys a conversation
/// took away, fires nothing. Held to the end, both fire the Sniper Shot.
fn dropped_hold() -> Result<String, String> {
    let kinds = |held_ms, tap_fires| {
        held(Blaster::Rifle, held_ms, 1500, tap_fires)
            .iter()
            .map(|shot| shot.special.is_some())
            .collect::<Vec<_>>()
    };
    let half = [true, false].map(|tap_fires| kinds(STEADY_MS / 2, tap_fires));
    let whole = [true, false].map(|tap_fires| kinds(STEADY_MS + 50, tap_fires));
    check(
        half == [vec![false], vec![]] && whole == [vec![true], vec![true]],
        format!(
            "Sniper Shot or not, of each shot fired by a player and by a mind: let go early {half:?}, let go steady {whole:?}"
        ),
    )
}

/// The time each gun's Sniper Shot counts for its damage. With a cost it is
/// at least the rule's floor. With none it is the gun's own pace or the
/// steadying time, so a character that pays nothing gains no damage a
/// second.
fn free_shot() -> Result<String, String> {
    let floor = rules::feats::specials::sniper_shot::MIN_CADENCE_MS;
    let rows = [Blaster::Repeater, Blaster::Rifle, Blaster::Pistol].map(|blaster| {
        let paces = [1500, 0].map(|cost| {
            held(blaster, STEADY_MS + 50, cost, true)
                .first()
                .map_or(0, |shot| shot.cadence_ms)
        });
        let own = weapons::pace_ms_with_rules(blaster, &rules::DEFAULTS).max(STEADY_MS as u32);
        (blaster, paces, [own.max(floor), own])
    });
    check(
        rows.iter().all(|(_, got, want)| got == want),
        format!("(gun, ms counted when paid for and when free, wanted): {rows:?}"),
    )
}
