//! Deterministic Kahn topological load-order solver for `ModManifest` entries.
//!
//! Uses the player's declared profile layer order (`profile_index`) as the
//! primary tie-breaker so independent mods honor player load order, falling
//! back to `manifest.id` only when `profile_index` is absent.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::fmt;
use std::path::PathBuf;

use vfs::Game;

use crate::manifest::ModManifest;

/// Unsolved mod input to [`solve_order`].
#[derive(Clone, Debug)]
pub struct ModEntry {
    pub manifest: ModManifest,
    pub root: PathBuf,
    /// Position of this mod in the player's active profile (`None` outside a profile).
    pub profile_index: Option<usize>,
}

/// One resolved mod in final deterministic load order (lowest to highest precedence).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SolvedMod {
    pub manifest: ModManifest,
    pub root: PathBuf,
    pub profile_index: Option<usize>,
}

/// Result of [`solve_order`]: mods ordered from lowest to highest precedence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SolvedOrder {
    pub mods: Vec<SolvedMod>,
}

/// Errors produced while solving mod dependencies and ordering constraints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SolveError {
    DuplicateMod(String),
    WrongGame {
        mod_id: String,
        found: Game,
        expected: Game,
    },
    MissingDependency {
        mod_id: String,
        requires: String,
    },
    Conflict {
        mod_a: String,
        mod_b: String,
    },
    Cycle(Vec<String>),
}

impl fmt::Display for SolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SolveError::DuplicateMod(id) => write!(f, "duplicate mod id {id:?} in active layers"),
            SolveError::WrongGame {
                mod_id,
                found,
                expected,
            } => write!(
                f,
                "mod {mod_id:?} targets game {}, expected {}",
                found.key(),
                expected.key()
            ),
            SolveError::MissingDependency { mod_id, requires } => {
                write!(f, "mod {mod_id:?} requires missing mod {requires:?}")
            }
            SolveError::Conflict { mod_a, mod_b } => {
                write!(f, "mod {mod_a:?} conflicts with active mod {mod_b:?}")
            }
            SolveError::Cycle(cycle) => {
                write!(
                    f,
                    "cyclic mod load-order constraints: {}",
                    cycle.join(" -> ")
                )
            }
        }
    }
}

impl std::error::Error for SolveError {}

/// Solves deterministic mod load order across `entries`.
///
/// Edge direction `u -> v` means `u` loads before `v` (so `v` overrides `u` on conflict).
pub fn solve_order(
    entries: &[ModEntry],
    expected_game: Option<Game>,
) -> Result<SolvedOrder, SolveError> {
    if entries.is_empty() {
        return Ok(SolvedOrder { mods: Vec::new() });
    }

    let mut by_id: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, entry) in entries.iter().enumerate() {
        if let Some(expected) = expected_game
            && entry.manifest.game != expected
        {
            return Err(SolveError::WrongGame {
                mod_id: entry.manifest.id.clone(),
                found: entry.manifest.game,
                expected,
            });
        }
        if by_id.insert(entry.manifest.id.as_str(), idx).is_some() {
            return Err(SolveError::DuplicateMod(entry.manifest.id.clone()));
        }
    }

    let n = entries.len();
    let mut edges: BTreeSet<(usize, usize)> = BTreeSet::new();

    for (idx, entry) in entries.iter().enumerate() {
        let m = &entry.manifest;
        for req in &m.requires_mods {
            let Some(&dep_idx) = by_id.get(req.as_str()) else {
                return Err(SolveError::MissingDependency {
                    mod_id: m.id.clone(),
                    requires: req.clone(),
                });
            };
            if dep_idx != idx {
                edges.insert((dep_idx, idx));
            }
        }
        for conf in &m.conflicts {
            if let Some(&other_idx) = by_id.get(conf.as_str())
                && other_idx != idx
            {
                return Err(SolveError::Conflict {
                    mod_a: m.id.clone(),
                    mod_b: entries[other_idx].manifest.id.clone(),
                });
            }
        }
        for after_id in &m.after {
            let Some(&before_idx) = by_id.get(after_id.as_str()) else {
                return Err(SolveError::MissingDependency {
                    mod_id: m.id.clone(),
                    requires: after_id.clone(),
                });
            };
            if before_idx != idx {
                edges.insert((before_idx, idx));
            }
        }
        for before_id in &m.before {
            if let Some(&after_idx) = by_id.get(before_id.as_str())
                && after_idx != idx
            {
                edges.insert((idx, after_idx));
            }
        }
    }

    // Apply `optional_after` constraints softly: ignore missing targets and skip
    // any edge that would introduce a cycle with hard constraints or earlier
    // soft constraints (ordered deterministically by profile_index, then mod id).
    let mut opt_order: Vec<usize> = (0..n).collect();
    opt_order.sort_by_key(|&idx| {
        (
            entries[idx].profile_index.unwrap_or(usize::MAX),
            entries[idx].manifest.id.as_str(),
            idx,
        )
    });
    for idx in opt_order {
        for opt_id in &entries[idx].manifest.optional_after {
            if let Some(&before_idx) = by_id.get(opt_id.as_str())
                && before_idx != idx
                && !edges.contains(&(before_idx, idx))
                && !has_path(&edges, n, idx, before_idx)
            {
                edges.insert((before_idx, idx));
            }
        }
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut in_degree: Vec<usize> = vec![0; n];
    for (u, v) in edges {
        adj[u].push(v);
        in_degree[v] += 1;
    }

    let priority_key = |idx: usize| -> (usize, &str, usize) {
        (
            entries[idx].profile_index.unwrap_or(usize::MAX),
            entries[idx].manifest.id.as_str(),
            idx,
        )
    };

    let mut ready: BinaryHeap<Reverse<(usize, &str, usize)>> = BinaryHeap::new();
    for (idx, &deg) in in_degree.iter().enumerate() {
        if deg == 0 {
            ready.push(Reverse(priority_key(idx)));
        }
    }

    let mut ordered_indices = Vec::with_capacity(n);
    while let Some(Reverse((_, _, u))) = ready.pop() {
        ordered_indices.push(u);
        for &v in &adj[u] {
            in_degree[v] -= 1;
            if in_degree[v] == 0 {
                ready.push(Reverse(priority_key(v)));
            }
        }
    }

    if ordered_indices.len() != n {
        return Err(SolveError::Cycle(extract_cycle(entries, &adj, &in_degree)));
    }

    let mods = ordered_indices
        .into_iter()
        .map(|idx| SolvedMod {
            manifest: entries[idx].manifest.clone(),
            root: entries[idx].root.clone(),
            profile_index: entries[idx].profile_index,
        })
        .collect();

    Ok(SolvedOrder { mods })
}

fn has_path(edges: &BTreeSet<(usize, usize)>, n: usize, start: usize, target: usize) -> bool {
    if start == target {
        return true;
    }
    let mut visited = vec![false; n];
    let mut stack = vec![start];
    visited[start] = true;
    while let Some(u) = stack.pop() {
        for &(_, v) in edges.range((u, 0)..=(u, usize::MAX)) {
            if v == target {
                return true;
            }
            if !visited[v] {
                visited[v] = true;
                stack.push(v);
            }
        }
    }
    false
}

fn extract_cycle(entries: &[ModEntry], adj: &[Vec<usize>], in_degree: &[usize]) -> Vec<String> {
    let remaining: Vec<usize> = in_degree
        .iter()
        .enumerate()
        .filter_map(|(idx, &deg)| (deg > 0).then_some(idx))
        .collect();
    if remaining.is_empty() {
        return Vec::new();
    }

    let mut state = vec![0u8; entries.len()]; // 0 unvisited, 1 visiting, 2 done
    let mut stack: Vec<usize> = Vec::new();
    for start in remaining {
        if state[start] == 0
            && let Some(cycle) = dfs_cycle(start, adj, in_degree, &mut state, &mut stack)
        {
            return cycle
                .into_iter()
                .map(|i| entries[i].manifest.id.clone())
                .collect();
        }
    }
    Vec::new()
}

fn dfs_cycle(
    u: usize,
    adj: &[Vec<usize>],
    in_degree: &[usize],
    state: &mut [u8],
    stack: &mut Vec<usize>,
) -> Option<Vec<usize>> {
    state[u] = 1;
    stack.push(u);
    for &v in &adj[u] {
        if in_degree[v] == 0 {
            continue;
        }
        if state[v] == 1 {
            if let Some(pos) = stack.iter().position(|&x| x == v) {
                let mut cycle = stack[pos..].to_vec();
                cycle.push(v);
                return Some(cycle);
            }
        } else if state[v] == 0
            && let Some(cycle) = dfs_cycle(v, adj, in_degree, state, stack)
        {
            return Some(cycle);
        }
    }
    stack.pop();
    state[u] = 2;
    None
}
