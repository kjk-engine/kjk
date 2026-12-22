//! The adaptive rate of the reliable channel (`link::Rate`) over links that
//! are slower than the configured rate, that lose packets, and that change
//! while data is sent.

use super::*;

const SECOND_US: u64 = 1_000_000;
/// How long each link is used. Data waits the whole time.
const SECONDS: u64 = 15;
/// The rate must have settled by then.
const SETTLED_S: u64 = 3;
/// When a link changes, and when the rate must have come back.
const CHANGE_S: u64 = 5;
const BACK_S: u64 = CHANGE_S + 5;
/// The most that may be sent again, in percent.
const MAX_RESENT: f64 = 35.0;
const MESSAGE: usize = 16 * 1024;

/// A link and what happens to it.
struct Case {
    name: &'static str,
    path: Conditions,
    /// The path from `CHANGE_S` on.
    change: Option<Conditions>,
    /// The most that may be sent, in percent of the link.
    most: f64,
}

/// What the link sent and got through from some time to the end.
struct Used {
    sent: f64,
    arrived: f64,
    resent: f64,
    lowest: u64,
}

fn path(kbps: u64, loss_percent: u64, delay_ms: u64, jitter_ms: u64) -> Conditions {
    Conditions {
        rate_bps: Some(kbps * 1000),
        loss_ppm: loss_percent * 10_000,
        ..conditions(delay_ms, jitter_ms)
    }
}

/// Sends reliable data over `case`'s link for `SECONDS`. The answers come
/// back over a link of the same length that no rate limits.
fn play(case: &Case) -> Used {
    let back = |path: Conditions| Conditions {
        rate_bps: None,
        ..path
    };
    let mut duo = Duo::new(1, case.path, back(case.path), Config::default());
    let from = NetTime(
        SECOND_US
            * if case.change.is_some() {
                BACK_S
            } else {
                SETTLED_S
            },
    );
    let end = NetTime(SECOND_US * SECONDS);
    let mut change = case.change;
    let mut start = None;
    let mut lowest = link::DEFAULT_BUDGET;
    duo.run(|duo| {
        let now = duo.now();
        duo.links[1].take_messages().for_each(drop);
        duo.links[0].take_acked().for_each(drop);
        while duo.links[0].reliable_in_flight() < 60 {
            if duo.links[0].send_reliable(&[7; MESSAGE]).is_err() {
                break;
            }
        }
        lowest = lowest.min(duo.links[0].rate().unwrap_or(0));
        if now.0 >= CHANGE_S * SECOND_US
            && let Some(path) = change.take()
        {
            let [a, b] = duo.peers;
            duo.net.set_path(a, b, path);
            duo.net.set_path(b, a, back(path));
        }
        if now >= from {
            start.get_or_insert((duo.links[0].stats(), duo.links[0].acked_bytes()));
        }
        (now < end).then_some(now.plus(50_000).min(end))
    });
    let link = (case.path.rate_bps.unwrap_or(u64::MAX) / 8).min(link::DEFAULT_BUDGET);
    let stats = duo.links[0].stats();
    let (before, arrived_before) = start.unwrap_or((link::Stats::default(), 0));
    let seconds = (end.since(from)) as f64 / SECOND_US as f64;
    let of_link = |bytes: u64| bytes as f64 / seconds / link as f64 * 100.0;
    Used {
        sent: of_link(stats.slice_bytes_sent - before.slice_bytes_sent),
        arrived: of_link(duo.links[0].acked_bytes() - arrived_before),
        resent: percent(stats.resends, stats.slices_sent),
        lowest,
    }
}

/// The reliable channel uses 70% to 105% of links that are slower and faster
/// than the configured rate, with and without loss. After a link changed it is
/// back there within 5 s.
pub(super) fn probe_rate_adapts() -> Probes {
    // The rate rises until the queue on the path is full, so it is above the
    // link's own for a while. The delay rule never goes below 64 KiB/s, which
    // is 105% of 0.5 Mbps.
    let steady = [
        ("0.5 Mbps", path(500, 0, 50, 0), 115.0),
        ("0.5 Mbps with 8% loss", path(500, 8, 50, 0), 115.0),
        ("1 Mbps", path(1000, 0, 50, 0), 105.0),
        ("1 Mbps with 8% loss", path(1000, 8, 50, 0), 105.0),
        ("4 Mbps", path(4000, 0, 50, 0), 100.0),
        ("4 Mbps with 8% loss", path(4000, 8, 50, 0), 100.0),
        ("100 Mbps", path(100_000, 0, 50, 0), 100.0),
        ("100 Mbps with 8% loss", path(100_000, 8, 50, 0), 100.0),
    ]
    .map(|(name, path, most)| Case {
        name,
        path,
        change: None,
        most,
    });
    let changed = [
        ("1 Mbps, then 100 ms longer", 1000, (100, 0)),
        ("1 Mbps, then 40 ms of jitter", 1000, (50, 40)),
        ("4 Mbps, then 100 ms longer", 4000, (100, 0)),
        ("4 Mbps, then 40 ms of jitter", 4000, (50, 40)),
    ]
    .map(|(name, kbps, (delay, jitter))| Case {
        name,
        path: path(kbps, 0, 50, 0),
        change: Some(path(kbps, 0, delay, jitter)),
        most: 105.0,
    });
    let mut probes = Probes::default();
    for case in steady.iter().chain(&changed) {
        let used = play(case);
        let clean = case.path.rate_bps >= Some(4_000_000)
            && case.path.loss_ppm == 0
            && case.change.is_none();
        probes.check(
            &format!("rate: {}", case.name),
            &format!(
                "the reliable channel sends 70% to {:.0}% of what the link takes, {}, and sends less than {MAX_RESENT:.0}% again{}",
                case.most,
                if case.change.is_some() {
                    "5 s after the change"
                } else {
                    "3 s after the start"
                },
                if clean { "; the rate never changes" } else { "" }
            ),
            (70.0..=case.most).contains(&used.sent)
                && used.arrived >= 70.0
                && used.resent < MAX_RESENT
                && (!clean || used.lowest == link::DEFAULT_BUDGET),
            format!(
                "sent {:.0}%, arrived {:.0}%, sent again {:.1}%, lowest rate {} KiB/s",
                used.sent,
                used.arrived,
                used.resent,
                used.lowest / 1024
            ),
        );
    }
    probes
}
