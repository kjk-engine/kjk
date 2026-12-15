//! Snapshot wire round-trip probes for [`Shooting`].
//!
//! Real-time bloom, stance spread, kick, and disc probes live in
//! `combat_action::fire::bloom_probes`.

use crate::combat::specials::{Shooting, ShootingWire as _};
use crate::probe::{Checks, check};
use crate::wire::{Reader, Versions, Writer};

pub fn probes() -> Checks {
    vec![
        ("shooting_round_trips", round_trips()),
        ("old_snapshots_read_no_bloom", old_snapshots()),
    ]
}

fn sample() -> Shooting {
    Shooting {
        bloom_mdeg: 1234,
        kick_mdeg: [-2500, 300],
        fired_at: 98_765,
        ..Shooting::default()
    }
}

fn round_trips() -> Result<String, String> {
    let mut out = Writer::default();
    sample().encode(&mut out);
    let read = Shooting::decode(&mut Reader::new("probe", &out.0));
    check(read.as_ref() == Ok(&sample()), format!("{read:?}"))
}

fn old_snapshots() -> Result<String, String> {
    let mut out = Writer::default();
    sample().encode(&mut out);
    let versions = Versions {
        snapshot: crate::since::snapshot::FEAT_DYNAMIC_CROSSHAIR.1 - 1,
        ..Versions::THIS_BUILD
    };
    let cut = out.0.len() - 2 - 4 - 8 - 4 - 2;
    let mut input = Reader::new("probe", &out.0[..cut]).with_versions(versions);
    let read = Shooting::decode(&mut input).map(|s| (s.bloom_mdeg, s.kick_mdeg, s.fired_at));
    let ok = read == Ok((0, [0, 0], 0)) && input.finish().is_ok();
    check(ok, format!("older snapshot reads {read:?}"))
}
