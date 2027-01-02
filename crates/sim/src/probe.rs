//! What the probe groups (`kjk sim probes`) share. The scenes in the modules here are also for
//! the checks of the crates below the game, which must not use `sim_probes`.

pub mod character;
pub mod guards;
pub mod mod_game;
pub mod star_map;

/// A group's checks, each by name: passed with what it saw, or failed with
/// it.
pub type Checks = Vec<(&'static str, Result<String, String>)>;

/// What a check saw, passed when `ok`.
pub fn check(ok: bool, what: String) -> Result<String, String> {
    if ok { Ok(what) } else { Err(what) }
}

/// An error with those of the `wanted` names that fit nothing. A program that runs checks by
/// name has to fail with it. Otherwise a wrong name looks like checks that passed, because none
/// of them ran.
pub fn all_fit<N: AsRef<str>>(wanted: &[N], fits: impl Fn(&str) -> bool) -> Result<(), String> {
    let names = wanted.iter().map(AsRef::as_ref);
    let wrong: Vec<String> = names
        .filter(|name| !fits(name))
        .map(|name| format!("{name:?}"))
        .collect();
    match wrong.is_empty() {
        true => Ok(()),
        false => Err(format!("no check has the name {}", wrong.join(" or "))),
    }
}

/// What becomes of a check with the switch `--need-games`. A check that was skipped, because a game
/// or a module that it needs is missing, fails. A check says so with the word "skipped" at the
/// start or at the end of its text.
pub fn not_skipped(result: Result<String, String>) -> Result<String, String> {
    match result {
        Ok(said) if said.starts_with("skipped") || said.ends_with("skipped") => {
            Err(format!("{said}, and --need-games does not allow that"))
        }
        other => other,
    }
}

/// The checks `names`, each failed with the same `why`.
pub fn failed<const N: usize>(names: [&'static str; N], why: String) -> Checks {
    names.map(|name| (name, Err(why.clone()))).into()
}

/// A check that ran: `Ok` with the verdict of its assertion, or `Err` when
/// the check could not get as far as its assertion (data it could not read,
/// a scene that did not start, a hit that never came).
pub type Ran = Result<Result<String, String>, String>;

/// A check that is expected to fail because the engine lacks `missing`.
/// Only the check's assertion may fail as expected. A failed assertion is
/// reported as a pass that says "expected to fail" and names what is
/// missing. A passed assertion is reported as a failure, so that the change
/// which adds the missing piece must also remove the marker. A check that
/// could not get as far as its assertion fails as any other check does.
pub fn expected_failure(missing: &str, ran: Ran) -> Result<String, String> {
    match ran {
        Err(why) => Err(format!(
            "the check could not run, so it does not count as expected to fail: {why}"
        )),
        Ok(Err(saw)) => Ok(format!("expected to fail: {missing} Saw: {saw}")),
        Ok(Ok(saw)) => Err(format!(
            "passed, but it is marked as expected to fail ({missing}). Remove the marker. Saw: {saw}"
        )),
    }
}

/// A script library for a probe: `catalog`'s routines (as `nwscript.nss`
/// declares them, each after its `// N`) and `scripts` by name, with no
/// talents.
pub fn library<N: Into<String>>(
    catalog: &str,
    scripts: impl IntoIterator<Item = (N, fmt_odyssey::ncs::Ncs)>,
) -> crate::script::Library {
    library_with(catalog, scripts, crate::script::Talents::default())
}

/// A library with no scripts holding the creature templates `creatures`
/// and the item templates `items`.
pub fn library_of(
    creatures: impl IntoIterator<Item = crate::module::ObjectData>,
    items: crate::inventory::Catalog,
) -> crate::script::Library {
    let creatures = creatures
        .into_iter()
        .map(|facts| (facts.template.clone(), std::sync::Arc::new(facts)))
        .collect();
    library("", std::iter::empty::<(String, fmt_odyssey::ncs::Ncs)>())
        .with_creatures(creatures)
        .with_items(items)
}

/// `library`, with `talents`.
pub fn library_with<N: Into<String>>(
    catalog: &str,
    scripts: impl IntoIterator<Item = (N, fmt_odyssey::ncs::Ncs)>,
    talents: crate::script::Talents,
) -> crate::script::Library {
    crate::script::Library::new(
        script_ncs::catalog::Catalog::parse(catalog).expect("the probe's catalog parses"),
        scripts
            .into_iter()
            .map(|(name, ncs)| (name.into(), ncs))
            .collect(),
        talents,
    )
}

/// A conversation with every field set (a party one, locked, its listener
/// `ObjectId(2)`, filmed from a default angle with locks on its turns).
pub fn conversation() -> crate::script::dialogue::Conversation {
    use script_ncs::vm::ObjectId;
    use std::collections::BTreeMap;
    crate::script::dialogue::Conversation {
        id: 3,
        dialog: "end_trask01".into(),
        owner: ObjectId(7),
        pc: ObjectId(1),
        asker: ObjectId(2),
        partner: ObjectId(8),
        entry: 55,
        speaker: ObjectId(7),
        replies: vec![74, 72],
        shown_ms: 1310,
        until_ms: u64::MAX,
        auto: false,
        paused: true,
        marks: BTreeMap::from([(1, 1), (2, 0)]),
        camera: 17,
        listener: ObjectId(2),
        joined: vec![ObjectId(4), ObjectId(5)],
        party: true,
        locked: true,
        runs_on: false,
        asking: ObjectId(4),
        waits_for: ObjectId(6),
        dealt: ObjectId(5),
        angle: 2,
        cursor: 5,
        step: 3,
        forward: true,
        defaults_seen: true,
        angles: vec![(55, 2), (0x8000 | 74, 1)],
        voice_cursor: 11,
        voices: vec![(55, 3)],
        listener_now: ObjectId(2),
        pair: (ObjectId(7), ObjectId(4)),
        lock_turn: vec![ObjectId(7)],
        lock_head: vec![ObjectId(2), ObjectId(4)],
        clip_from_ms: 1250,
        chosen: Some(crate::script::dialogue::Chosen {
            nth: 1,
            by: ObjectId(4),
            from_ms: 1400,
            until_ms: 2900,
        }),
    }
}

/// The navigation mesh over the proving ground's room `ground`.
pub fn ground_nav(ground: &crate::Level) -> collision::nav::NavMesh {
    let [p, q, r, s] = [[-7.5, -5.5], [7.5, -5.5], [7.5, 5.5], [-7.5, 5.5]]
        .map(|[x, y]| crate::determinism::ground_point(x, y, 0.0));
    let mut nav = collision::nav::NavMesh::build(
        &[[p, q, r], [p, r, s]],
        crate::walk::CLEARANCE * collision::UNIT,
    );
    if let Some(level) = ground.collision().level() {
        nav.mark(level);
    }
    nav
}
