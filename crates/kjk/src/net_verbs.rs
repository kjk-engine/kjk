//! `kjk net probes`: the evidence for the network core (`net::probes`) and for
//! sessions with several cells (`universe_host::probes`). `kjk net cells`: the
//! long experiments on such sessions. Each group is printed with its checks,
//! what it measured and how long it took, and written to `facts.json`.

use serde_json::json;
use std::process::ExitCode;
use std::time::Instant;

use net::probes::Probes;
use universe_host::probes::{bad_link, hostile_cells};

/// The network's probes, or only the groups and the sessions with cells whose
/// name contains `only`.
pub fn probes(only: Option<&str>) -> ExitCode {
    let groups = net::probes::groups().into_iter();
    let Some(only) = only else {
        return report("net probes", groups.chain(universe_host::probes::groups()));
    };
    let mut sessions = universe_host::probes::sessions();
    sessions.retain(|(name, _)| name.contains(only));
    let sessions = (!sessions.is_empty()).then(|| {
        let run = move || universe_host::probes::play(&sessions);
        ("sessions with cells", play(run))
    });
    let groups = groups.filter(|(name, _)| name.contains(only));
    let groups = groups.map(|(name, run)| (name, play(run)));
    report("net probes", groups.chain(sessions))
}

/// An experiment of `kjk net cells`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
#[value(rename_all = "snake_case")]
pub(crate) enum Experiment {
    /// Four players with a bad connection fight in a module and on board a ship
    BadLink,
    /// One of two players sends lies
    HostileCells,
}

#[derive(clap::Args)]
pub(crate) struct CellsArgs {
    /// Only this experiment
    #[arg(long, value_enum)]
    only: Option<Experiment>,
    /// How long `bad_link` plays: so many rounds of a little more than a minute
    #[arg(long, default_value_t = 10)]
    minutes: usize,
    /// The sessions of `hostile_cells`, as `1..200` with both ends
    #[arg(long, default_value = "1..200", value_parser = seeds)]
    seed: (u64, u64),
}

fn seeds(text: &str) -> Result<(u64, u64), String> {
    let ends = text.split_once("..").unwrap_or((text, text));
    let number = |end: &str| end.parse().map_err(|_| format!("`{end}` is no number"));
    let (first, last) = (number(ends.0)?, number(ends.1)?);
    (first <= last)
        .then_some((first, last))
        .ok_or_else(|| "the first seed is after the last one".into())
}

/// The experiments on sessions with several cells.
pub(crate) fn cells(args: &CellsArgs) -> ExitCode {
    let experiments = [Experiment::BadLink, Experiment::HostileCells].into_iter();
    let wanted = experiments.filter(|one| args.only.is_none_or(|only| only == *one));
    let groups = wanted.map(|one| match one {
        Experiment::BadLink => ("a bad link", play(|| bad_link(args.minutes))),
        Experiment::HostileCells => {
            let (first, last) = args.seed;
            ("a hostile player", play(move || hostile_cells(first..=last)))
        }
    });
    report("net cells", groups)
}

fn play<'a>(experiment: impl FnOnce() -> Probes + 'a) -> Box<dyn FnOnce() -> Probes + 'a> {
    Box::new(experiment)
}

/// Runs `groups` and reports each check.
fn report(
    verb: &str,
    groups: impl Iterator<Item = (&'static str, impl FnOnce() -> Probes)>,
) -> ExitCode {
    let mut all = Probes::default();
    let mut timings = Vec::new();
    for (name, run) in groups {
        let started = Instant::now();
        let probes = run();
        let seconds = started.elapsed().as_secs_f64();
        outln!("{name} ({seconds:.2} s):");
        for probe in &probes.list {
            outln!(
                "  {} {}: {}\n         {}",
                if probe.pass { "ok  " } else { "FAIL" },
                probe.name,
                probe.expect,
                probe.detail
            );
        }
        timings.push(json!({ "group": name, "seconds": seconds }));
        all.extend(probes);
    }
    outln!("measures:");
    for measure in &all.measures {
        outln!("  {} = {:.3} {}", measure.name, measure.value, measure.unit);
    }
    let failed = all.failed();
    outln!("{} checks, {failed} failed", all.list.len());
    crate::run_files::write_facts(json!({
        "verb": verb,
        "checks": all.list.iter().map(|probe| json!({
            "name": probe.name,
            "expect": probe.expect,
            "detail": probe.detail,
            "pass": probe.pass,
        })).collect::<Vec<_>>(),
        "measures": all.measures.iter().map(|measure| json!({
            "name": measure.name,
            "value": measure.value,
            "unit": measure.unit,
        })).collect::<Vec<_>>(),
        "timings": timings,
        "failed": failed,
    }));
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
