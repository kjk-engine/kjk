//! What the probe groups (`kjk sim probes`) share.

/// A group's checks, each by name: passed with what it saw, or failed with
/// it.
pub type Checks = Vec<(&'static str, Result<String, String>)>;

/// What a check saw, passed when `ok`.
pub fn check(ok: bool, what: String) -> Result<String, String> {
    if ok { Ok(what) } else { Err(what) }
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
pub(crate) fn library<N: Into<String>>(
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
pub(crate) fn library_with<N: Into<String>>(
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
