//! `kjk import <game>` (`docs/IMPORT.md`, part 2): an install's shared data
//! made once into the store every worktree shares: every item and creature
//! template (`sim::pack::Templates`) and every voiced line's length. Plans
//! then take them (`session::AreaCache::with_imported`) and read only what a
//! module's own archives add.
//!
//! Keys: the templates by the install's world data (`Fingerprint::world`),
//! the voices by the voice folders' digests, each with its format word; an
//! install that changes there gets new products, the old ones left for
//! `kjk store gc`.

use std::collections::BTreeMap;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use serde_json::json;
use session::imported::{self, Imported};
use store::{Key, Store};
use vfs::fingerprint::Fingerprint;
use vfs::resolver::Resolver;
use vfs::{Discovery, Game};

use crate::installs::Install;
use crate::lifecycle::Installer;
use crate::modules::ResolverSource;
use crate::run_files::Report;

/// The voice folders (K1's `streamwaves`, TSL's `streamvoice`).
const VOICE_FOLDERS: [&str; 2] = ["streamwaves", "streamvoice"];

pub(crate) fn kind(game: Game, product: &str) -> String {
    format!("import/{}/{product}", game.key())
}

fn voices_key(print: &Fingerprint, profile: Option<[u8; 32]>) -> Key {
    let mut voices: Vec<&[u8]> = VOICE_FOLDERS
        .iter()
        .map(|folder| {
            print
                .groups
                .get(*folder)
                .map_or(&b""[..], |(digest, _)| digest.as_bytes())
        })
        .collect();
    for (group, (digest, _)) in &print.groups {
        if let Some(rest) = group.strip_prefix("workshop/")
            && let Some((_, folder)) = rest.split_once('/')
            && VOICE_FOLDERS.contains(&folder)
        {
            voices.push(group.as_bytes());
            voices.push(digest.as_bytes());
        }
    }
    if let Some(profile) = &profile {
        voices.push(b"profile");
        voices.push(profile);
    }
    Key::of(imported::VOICES_FORMAT, &voices)
}

/// The templates' and the voices' keys for an install so fingerprinted.
/// Includes the install's full world digest (`install.world(print)`, covering
/// `full_profile_digest`) so a mod never poisons the stock template cache
/// (finding 1).
fn keys(install: &Install, print: &Fingerprint) -> (Key, Key) {
    let world = install.world(print).digest;
    // The rulebook's edition: its table changes are in the templates read.
    let edition = rules::EDITION.to_le_bytes();
    let templates = Key::of(
        &format!("{}/{}", imported::TEMPLATES_FORMAT, sim::pack::VERSION),
        &[&world, &edition],
    );
    (templates, voices_key(print, install.full_profile_digest()))
}

/// The template and area-bake cache keys (`(templates_key, world_digest)`)
/// that `area_cache` uses for `install`. Every cache key that a mod can change
/// includes `full_profile_digest` (finding 1).
pub fn area_cache_keys(install: &Install) -> Option<(Key, [u8; 32])> {
    let fingerprint = (!install.is_profiled())
        .then(|| install.fingerprint())
        .flatten();
    match fingerprint {
        Some(print) => {
            let (templates, _) = keys(install, print);
            Some((templates, install.world(print).digest))
        }
        None => {
            let world = install.fast_world_digest()?;
            let edition = rules::EDITION.to_le_bytes();
            let templates = Key::of(
                &format!(
                    "{}/{}/meta-v1",
                    imported::TEMPLATES_FORMAT,
                    sim::pack::VERSION
                ),
                &[&world, &edition],
            );
            Some((templates, world))
        }
    }
}

/// The plans' cache for this install: with the import's products, made
/// first when missing (never imported, or a format's version moved),
/// keeping its areas' collision and navigation in the store (both need its
/// fingerprint from the cache alone: no file is hashed here). `from_store`
/// false: none of it, everything read and built from the install (for
/// comparing).
pub(crate) fn area_cache(install: &Install, from_store: bool) -> session::AreaCache {
    if !from_store {
        return session::AreaCache::default();
    }
    let game = install.game;
    let Some(store) = Store::open() else {
        return session::AreaCache::default();
    };
    let fingerprint = (!install.is_profiled())
        .then(|| install.fingerprint())
        .flatten();
    let (templates, voices, world) = match fingerprint {
        Some(print) => {
            let (templates, voices) = keys(install, print);
            (templates, Some(voices), install.world(print).digest)
        }
        None => {
            let Some(world) = install.fast_world_digest() else {
                return session::AreaCache::default();
            };
            let edition = rules::EDITION.to_le_bytes();
            let templates = Key::of(
                &format!(
                    "{}/{}/meta-v1",
                    imported::TEMPLATES_FORMAT,
                    sim::pack::VERSION
                ),
                &[&world, &edition],
            );
            (templates, None, world)
        }
    };
    let loaded = || {
        let base = install.base().ok()?;
        let (_, templates) = product_valid(
            &store,
            game,
            "templates",
            &templates,
            false,
            |bytes| sim::pack::Templates::decode(bytes).map_err(|e| format!("templates: {e}")),
            || Ok(templates_of(base)),
        )
        .ok()?;
        let voices = match voices {
            Some(voices_key) => {
                match product_valid(
                    &store,
                    game,
                    "voices",
                    &voices_key,
                    false,
                    |bytes| {
                        imported::decode_voices(bytes)
                            .ok_or_else(|| "the voices do not decode".to_string())
                    },
                    || voices_of(base),
                ) {
                    Ok((_, voices)) => Some(voices),
                    Err(err) => {
                        bevy::log::warn!(
                            target: "import",
                            "failed to load imported voices cache; falling back to live reads: {err}"
                        );
                        None
                    }
                }
            }
            None => None,
        };
        Some(Imported { templates, voices })
    };
    let cache = match loaded() {
        Some(imported) => session::AreaCache::with_imported(Arc::new(imported)),
        None => session::AreaCache::default(),
    };
    cache.with_bakes(session::Bakes { store, world })
}

/// The install's `name` product from the store, validated by `validate`.
/// Corrupt cached files are logged, removed, and rebuilt automatically
/// (`Store::get_or_make_valid`).
fn product_valid<T>(
    store: &Store,
    game: Game,
    name: &str,
    key: &Key,
    force: bool,
    mut validate: impl FnMut(&[u8]) -> Result<T, String>,
    make: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<(bool, T), String> {
    let kind = kind(game, name);
    if force {
        let bytes = make()?;
        let value = validate(&bytes)?;
        store.put(&kind, key, &bytes).map_err(|e| e.to_string())?;
        return Ok((true, value));
    }
    store.get_or_make_valid(
        &kind,
        key,
        validate,
        |path, err| {
            bevy::log::warn!(
                target: "import",
                "discarding corrupt cached {name} entry {}: {err}",
                path.display()
            );
        },
        make,
    )
}

/// Every item and creature template, encoded.
fn templates_of(base: &Resolver) -> Vec<u8> {
    imported::templates(&ResolverSource(base)).encode()
}

/// Every voiced line's length (ms), by lowercase name, encoded.
///
/// Propagates transient I/O errors so a temporary read failure is never stored
/// in the shared cache as an absent voice file. Permanent per-file errors such
/// as missing or corrupt entries are treated as absent voices.
fn voices_of(base: &Resolver) -> Result<Vec<u8>, String> {
    use std::io::ErrorKind;

    // A voiced line is a WAV, or a mod's MP3 (`Resolver::stream`).
    let sounds = [fmt_odyssey::ResType::WAV, fmt_odyssey::ResType::BMU];
    let mut voices = BTreeMap::new();
    let folders = base
        .streams
        .iter()
        .filter(|layer| VOICE_FOLDERS.contains(&layer.name.to_ascii_lowercase().as_str()));
    for layer in folders {
        for ((name, restype), location) in &layer.resources {
            if !sounds.contains(restype) {
                continue;
            }
            let file = match location.read() {
                Ok(file) => file,
                Err(err)
                    if matches!(
                        err.kind(),
                        ErrorKind::NotFound | ErrorKind::InvalidData | ErrorKind::UnexpectedEof
                    ) =>
                {
                    continue;
                }
                Err(err) => return Err(format!("{}: {err}", location.path.display())),
            };
            if let Some(ms) = imported::voice_ms(&file) {
                voices.entry(name.to_ascii_lowercase()).or_insert(ms);
            }
        }
    }
    Ok(imported::encode_voices(&voices))
}

fn megabytes(bytes: usize) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

/// What [`prepare`] left in the store for an install.
pub struct Prepared {
    pub fingerprint: String,
    pub templates_key: Key,
    pub voices_key: Key,
    pub templates: sim::pack::Templates,
    pub voice_lines: usize,
}

/// The installer's install fingerprinted (its cache in the store) and its
/// shared data made into the store where missing (all of it with `force`),
/// each step told to `say` as it ends: what `kjk import` does before its
/// checks, and what the first-run setup does (`setup`).
pub fn prepare(
    installer: &Installer,
    force: bool,
    say: &mut dyn FnMut(String),
) -> Result<Prepared, String> {
    let game = installer.game;
    let store = crate::store_verbs::opened()?;
    let started = Instant::now();
    let print = vfs::fingerprint::fingerprint(
        game,
        installer.index(),
        Some(&crate::fingerprint_cache(game)),
    )
    .map_err(|e| e.to_string())?;
    say(format!(
        "fingerprint {}… of {} files ({} hashed, {} from the cache) in {:.1} s",
        &print.digest[..12],
        print.files,
        print.hashed,
        print.cached,
        started.elapsed().as_secs_f64()
    ));
    let (templates_key, voices_key) = keys(installer.install(), &print);
    let base = installer.base_resolver()?;

    let started = Instant::now();
    let mut templates_bytes = 0usize;
    let (made, templates) = product_valid(
        &store,
        game,
        "templates",
        &templates_key,
        force,
        |bytes| {
            templates_bytes = bytes.len();
            sim::pack::Templates::decode(bytes).map_err(|e| e.to_string())
        },
        || Ok(templates_of(base)),
    )?;
    say(format!(
        "templates: {} items, {} creatures, {} ({} in {:.1} s)",
        templates.items.len(),
        templates.creatures.len(),
        megabytes(templates_bytes),
        if made { "made" } else { "already there" },
        started.elapsed().as_secs_f64()
    ));

    let started = Instant::now();
    let mut voices_bytes = 0usize;
    let (made, voices) = product_valid(
        &store,
        game,
        "voices",
        &voices_key,
        force,
        |bytes| {
            voices_bytes = bytes.len();
            imported::decode_voices(bytes).ok_or_else(|| "the voices do not decode".to_string())
        },
        || voices_of(base),
    )?;
    say(format!(
        "voices: {} lines' lengths, {} ({} in {:.1} s)",
        voices.len(),
        megabytes(voices_bytes),
        if made { "made" } else { "already there" },
        started.elapsed().as_secs_f64()
    ));
    Ok(Prepared {
        fingerprint: print.digest.clone(),
        templates_key,
        voices_key,
        templates,
        voice_lines: voices.len(),
    })
}

/// `kjk import <game>`: fingerprints the install (its cache in the store),
/// makes what is missing (all of it with `force`), then checks that a plan
/// made from the store (the products, an area's bake) is the plan made from
/// the install.
pub fn import(discovery: &Discovery, game: &str, force: bool, module: &str) -> ExitCode {
    let mut report = Report::default();
    let run = |report: &mut Report| -> Result<serde_json::Value, String> {
        let game = Game::from_key(game).ok_or(format!("{game}: k1 or tsl"))?;
        let anims = Arc::new(sim::motion::AnimTable::stand_in());
        let installer = Installer::without_import(discovery, game, anims.clone())?;
        let Prepared {
            fingerprint,
            templates_key,
            voices_key,
            templates,
            voice_lines,
        } = prepare(&installer, force, &mut |line| outln!("  {line}"))?;
        report.check(
            !templates.items.is_empty() && !templates.creatures.is_empty() && voice_lines > 0,
            "the store holds the templates and the voices".to_string(),
        );

        // A plan from the store is the plan from the install: the products,
        // and the area baked by a first plan and read back by a second.
        let with = Installer::new(discovery, game, anims.clone())?;
        report.check(
            with.imported() && with.bakes(),
            "a new installer finds the products and keeps areas in the store (the fingerprint from its cache)".to_string(),
        );
        let timed = |installer: &Installer| -> Result<(sim::Level, f64, bool), String> {
            let started = Instant::now();
            let prepared = installer.prepare_one(module, None)?;
            let ms = started.elapsed().as_secs_f64() * 1000.0;
            let facts = &prepared.plan.facts;
            Ok((
                prepared.plan.level,
                ms,
                facts.cached && facts.gathered_stored,
            ))
        };
        let (live, live_ms, _) = timed(&installer)?;
        let (first, first_ms, _) = timed(&with)?;
        // N1: Wait for the background area-v7 bake writer to commit before
        // reopening a fresh installer to verify store readback.
        session::flush_pending_bakes(std::time::Duration::from_secs(5));
        let again = Installer::new(discovery, game, anims.clone())?;
        let (stored, stored_ms, from_store) = timed(&again)?;
        let digest = |level: &sim::Level| level.scripts().map(|library| library.digest());
        report.check(
            [&first, &stored]
                .iter()
                .all(|level| digest(level) == digest(&live) && level.digest() == live.digest()),
            format!(
                "{module} planned from the store is the same level, collision, navigation and library as from the install"
            ),
        );
        report.check(
            from_store,
            format!(
                "its area and script library read back from the store: {stored_ms:.0} ms a plan, against {live_ms:.0} ms from the install ({first_ms:.0} ms the first, baking it)"
            ),
        );
        Ok(json!({
            "game": game.key(),
            "fingerprint": fingerprint,
            "templates": templates_key.as_str(),
            "voices": voices_key.as_str(),
            "items": templates.items.len(),
            "creatures": templates.creatures.len(),
            "voice_lines": voice_lines,
            "plan_ms": { "live": live_ms, "first": first_ms, "stored": stored_ms },
        }))
    };
    match run(&mut report) {
        Ok(facts) => report.finish(facts),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Probes that the imported voices cache key stays identical for identical
/// base-only fingerprints and invalidates when Workshop voice groups are added
/// or modified.
#[cfg(feature = "probes")]
pub fn voices_key_probes() -> sim::probe::Checks {
    fn test_print(groups: BTreeMap<String, (String, usize)>) -> Fingerprint {
        Fingerprint {
            game: Game::Kotor2,
            workshop: Vec::new(),
            beneath: BTreeMap::new(),
            digest: "0".repeat(64),
            files: 0,
            bytes: 0,
            groups,
            sim_groups: BTreeMap::new(),
            sim_beneath: BTreeMap::new(),
            override_txi_flags: BTreeMap::new(),
            override_tpc_flags: BTreeMap::new(),
            additive_txi_diffs: BTreeMap::new(),
            hashed: 0,
            cached: 0,
        }
    }

    let base_only = test_print(BTreeMap::from([("streamvoice".into(), ("aaa".into(), 10))]));
    let base_copy = test_print(BTreeMap::from([("streamvoice".into(), ("aaa".into(), 10))]));
    let with_workshop = test_print(BTreeMap::from([
        ("streamvoice".into(), ("aaa".into(), 10)),
        ("workshop/485537937/streamvoice".into(), ("bbb".into(), 5)),
    ]));
    let modified_workshop = test_print(BTreeMap::from([
        ("streamvoice".into(), ("aaa".into(), 10)),
        ("workshop/485537937/streamvoice".into(), ("ccc".into(), 5)),
    ]));

    let base_k = voices_key(&base_only, None);
    let copy_k = voices_key(&base_copy, None);
    let workshop_k = voices_key(&with_workshop, None);
    let modified_k = voices_key(&modified_workshop, None);

    vec![
        (
            "identical base fingerprints keep voices key",
            sim::probe::check(
                base_k == copy_k,
                format!("base={base_k:?}, copy={copy_k:?}"),
            ),
        ),
        (
            "adding workshop voice group changes voices key",
            sim::probe::check(
                base_k != workshop_k,
                format!("base={base_k:?}, workshop={workshop_k:?}"),
            ),
        ),
        (
            "modifying workshop voice group changes voices key",
            sim::probe::check(
                workshop_k != modified_k,
                format!("workshop={workshop_k:?}, modified={modified_k:?}"),
            ),
        ),
    ]
}
