//! The adaptive rate of the reliable channel (`link::Rate`) over links that
//! are slower than the configured rate, that lose packets, that change or are
//! interrupted while data is sent, and that share one upload.

use super::*;
use std::collections::VecDeque;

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

/// What happens to a link at `CHANGE_S`.
#[derive(Clone, Copy, PartialEq)]
enum Change {
    None,
    Path(Conditions),
    /// Nothing arrives for this long, in ms: neither the data nor its answers,
    /// or only the answers.
    Cut(u64),
    CutAnswers(u64),
    /// The program that receives the data stands still for this long, in ms.
    Still(u64),
}

impl Change {
    /// How long it lasts, for one that ends.
    fn lasts_ms(self) -> Option<u64> {
        match self {
            Change::None | Change::Path(_) => None,
            Change::Cut(ms) | Change::CutAnswers(ms) | Change::Still(ms) => Some(ms),
        }
    }
}

/// A link and what happens to it.
struct Case {
    name: String,
    path: Conditions,
    change: Change,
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
    let dead = |path: Conditions| Conditions {
        loss_ppm: 1_000_000,
        ..path
    };
    let mut duo = Duo::new(1, case.path, back(case.path), Config::default());
    let from = NetTime(
        SECOND_US
            * if case.change == Change::None {
                SETTLED_S
            } else {
                BACK_S
            },
    );
    let end = NetTime(SECOND_US * SECONDS);
    let change_at = NetTime(CHANGE_S * SECOND_US);
    let mut changes = VecDeque::from([(change_at, case.change)]);
    if let Some(ms) = case.change.lasts_ms() {
        changes.push_back((change_at.plus(ms * 1000), Change::Path(case.path)));
    }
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
        if let Some((_, change)) = changes.pop_front_if(|(at, _)| *at <= now) {
            let there = case.path;
            let (there, answers) = match change {
                Change::Path(path) => (path, back(path)),
                Change::Cut(_) => (dead(there), dead(back(there))),
                Change::CutAnswers(_) => (there, dead(back(there))),
                Change::None | Change::Still(_) => (there, back(there)),
            };
            let [a, b] = duo.peers;
            duo.net.set_path(a, b, there);
            duo.net.set_path(b, a, answers);
            duo.still = matches!(change, Change::Still(_));
        }
        if now >= from {
            start.get_or_insert((duo.links[0].stats(), duo.links[0].acked_bytes()));
        }
        let next = changes.front().map_or(end, |(at, _)| *at);
        (now < end).then_some(now.plus(50_000).min(next))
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
/// than the configured rate, with and without loss. After a link changed or
/// was interrupted it is back there within 5 s.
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
        name: name.into(),
        path,
        change: Change::None,
        most,
    });
    let changed = [
        ("1 Mbps, then 100 ms longer", 1000, (100, 0)),
        ("1 Mbps, then 40 ms of jitter", 1000, (50, 40)),
        ("4 Mbps, then 100 ms longer", 4000, (100, 0)),
        ("4 Mbps, then 40 ms of jitter", 4000, (50, 40)),
    ]
    .map(|(name, kbps, (delay, jitter))| Case {
        name: name.into(),
        path: path(kbps, 0, 50, 0),
        change: Change::Path(path(kbps, 0, delay, jitter)),
        most: 105.0,
    });
    let interrupted = [1, 4, 100].into_iter().flat_map(|mbps| {
        let changes = [300, 600, 1000, 2000]
            .into_iter()
            .flat_map(|ms| [Change::Cut(ms), Change::CutAnswers(ms), Change::Still(ms)]);
        changes.map(move |change| Case {
            name: format!(
                "{mbps} Mbps, {}",
                match change {
                    Change::Cut(ms) => format!("interrupted for {ms} ms"),
                    Change::CutAnswers(ms) => format!("answers interrupted for {ms} ms"),
                    Change::Still(ms) => format!("the peer stands still for {ms} ms"),
                    Change::None | Change::Path(_) => String::new(),
                }
            ),
            path: path(mbps * 1000, 0, 50, 0),
            change,
            most: 105.0,
        })
    });
    let mut probes = Probes::default();
    for case in steady.into_iter().chain(changed).chain(interrupted) {
        let used = play(&case);
        let clean = case.path.rate_bps >= Some(4_000_000)
            && case.path.loss_ppm == 0
            && case.change == Change::None;
        probes.check(
            &format!("rate: {}", case.name),
            &format!(
                "the reliable channel sends 70% to {:.0}% of what the link takes, {}, and sends less than {MAX_RESENT:.0}% again{}",
                case.most,
                if case.change == Change::None {
                    "3 s after the start"
                } else {
                    "5 s after the change"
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
    one_upload(&mut probes);
    probes
}

/// 7 guests are sent reliable data without a break through one upload of
/// 5 Mbps. They start 0.7 s apart.
fn one_upload(probes: &mut Probes) {
    const GUESTS: usize = 7;
    const KBPS: u64 = 5000;
    const FROM_S: u64 = 10;
    const END_S: u64 = 40;
    let guest = |n: usize| Peer::Local(n as u32);
    let link = || Link::with_config(SESSION, NetTime(0), Config::default());
    let mut links: Vec<[Link; 2]> = (0..GUESTS).map(|_| [link(), link()]).collect();
    // One queue for the data of all guests, and one for their answers.
    let ways = [path(KBPS, 0, 30, 0), conditions(30, 0)];
    let mut ways = [0, 1].map(|way| Shaper::new(ways[way], way as u64));
    let mut before = None;
    let mut buf = Vec::with_capacity(MAX_DATAGRAM);
    for ms in 0..END_S * 1000 {
        let now = NetTime(ms * 1000);
        for (way, shaper) in ways.iter_mut().enumerate() {
            while let Some(datagram) = shaper.pop_due(now) {
                let Peer::Local(n) = datagram.to else {
                    continue;
                };
                let _ = links[n as usize][1 - way].receive(now, &datagram.bytes);
            }
        }
        // The host serves its guests in turn, so none is always first at the
        // full queue.
        for turn in 0..GUESTS {
            let n = (turn + ms as usize) % GUESTS;
            let [host, client] = &mut links[n];
            client.take_messages().for_each(drop);
            host.take_acked().for_each(drop);
            while ms >= 700 * n as u64
                && host.reliable_in_flight() < 60
                && host.send_reliable(&[7; MESSAGE]).is_ok()
            {}
            for (way, from) in [host, client].into_iter().enumerate() {
                while from.poll_transmit_into(now, &mut buf) {
                    ways[way].send(now, guest(n), &buf);
                }
            }
        }
        if ms == FROM_S * 1000 {
            before = Some((
                links
                    .iter()
                    .map(|[host, _]| host.acked_bytes())
                    .collect::<Vec<_>>(),
                ways[0].stats(),
            ));
        }
    }
    let Some((bytes, stats)) = before else {
        return;
    };
    let kib: Vec<u64> = (links.iter().zip(bytes))
        .map(|([host, _], before)| (host.acked_bytes() - before) / 1024 / (END_S - FROM_S))
        .collect();
    let end = ways[0].stats();
    let dropped = percent(
        end.queue_drops - stats.queue_drops,
        end.offered - stats.offered,
    );
    let fair = KBPS * 1000 / 8 / 1024 / GUESTS as u64;
    let slowest = kib.iter().copied().min().unwrap_or(0);
    probes.check(
        "rate: 7 guests through one upload of 5 Mbps",
        "from 10 s to 40 s each guest gets at least a third of an equal part, and at most 55% of the packets are dropped (67% at the configured rate)",
        slowest * 3 >= fair && dropped <= 55.0,
        format!("{kib:?} KiB/s, an equal part is {fair}; {dropped:.0}% dropped"),
    );
}
