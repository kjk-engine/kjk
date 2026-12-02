use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use store::{Key, Store, write_atomically};
use vfs::DirIndex;
use vfs::fingerprint::world_fingerprint;
use vfs::profile::{ProfileMount, blake3_file};

use crate::PatchError;
use crate::exec::{BaseWorld, ModStep, PatchReport, run_mods};
use crate::ini::select_namespace;

/// Store kind for materialized virtual TSLPatcher outputs (`store::Store::superseded` compatible).
pub const VPATCH_STORE_KIND: &str = "vpatch-v1";
/// Content-hash format identifier fed into `store::Key::of`.
pub const VPATCH_KEY_FORMAT: &str = "kjk-vpatch-v1";
const MANIFEST_FILE: &str = "manifest.txt";
const MANIFEST_HEADER: &str = "kjk-vpatch-manifest-v1";

/// Result of materializing a virtual patch chain into `store::Store`.
#[derive(Debug, Clone)]
pub struct CachedPatch {
    pub dir: PathBuf,
    pub digest: Key,
    pub cache_hit: bool,
    pub report: PatchReport,
}

/// Computes the deterministic `store::Key` for `(base, mount, steps)` and returns a
/// materialized virtual overlay directory from `store` (skipping re-execution on warm hit).
pub fn materialize_cached(
    store: &Store,
    base: &BaseWorld<'_>,
    mount: Option<&ProfileMount>,
    steps: &[ModStep<'_>],
) -> Result<CachedPatch, PatchError> {
    let mut mod_names = Vec::with_capacity(steps.len());
    let key_bytes = compute_key_payload(store, base, mount, steps, &mut mod_names)?;
    let key_slices: Vec<&[u8]> = key_bytes.iter().map(Vec::as_slice).collect();
    let digest = Key::of(VPATCH_KEY_FORMAT, &key_slices);
    let cache_dir = store.path(VPATCH_STORE_KIND, &digest);

    if let Some(files_written) = verify_cached_manifest(&cache_dir) {
        touch_manifest(&cache_dir.join(MANIFEST_FILE));
        let report = PatchReport {
            mods_applied: mod_names,
            files_written,
            ..PatchReport::default()
        };
        return Ok(CachedPatch {
            dir: cache_dir,
            digest,
            cache_hit: true,
            report,
        });
    }

    if cache_dir.exists() {
        let _ = fs::remove_dir_all(&cache_dir);
    }

    let output = run_mods(base, steps)?;

    let mut manifest = String::from(MANIFEST_HEADER);
    manifest.push('\n');
    for (rel, bytes) in &output.files {
        let target = cache_dir.join(rel);
        write_atomically(&target, bytes).map_err(|source| PatchError::Io {
            context: format!("materializing cached patch file {}", target.display()),
            source,
        })?;
        let hex = blake3::hash(bytes).to_hex();
        let _ = writeln!(manifest, "{hex}\t{rel}");
    }
    write_atomically(&cache_dir.join(MANIFEST_FILE), manifest.as_bytes()).map_err(|source| {
        PatchError::Io {
            context: format!("writing cache manifest in {}", cache_dir.display()),
            source,
        }
    })?;

    Ok(CachedPatch {
        dir: cache_dir,
        digest,
        cache_hit: false,
        report: output.report,
    })
}

fn compute_key_payload(
    store: &Store,
    base: &BaseWorld<'_>,
    mount: Option<&ProfileMount>,
    steps: &[ModStep<'_>],
    mod_names: &mut Vec<String>,
) -> Result<Vec<Vec<u8>>, PatchError> {
    let mut parts: Vec<Vec<u8>> = Vec::new();

    // 1. Target game
    parts.push(base.resolver.game.key().as_bytes().to_vec());

    // 2. Install base world digest + dialog.tlk BLAKE3 digest
    let fp_cache = store.named("vpatch-fp", "world.cache");
    let fp = world_fingerprint(base.resolver.game, base.index, &fp_cache, &mut |_, _| {}).map_err(
        |source| PatchError::Io {
            context: "computing base world fingerprint".to_string(),
            source,
        },
    )?;
    parts.push(fp.world().digest.to_vec());

    let tlk_digest = if let Some(copy) = base.index.copies("dialog.tlk").last() {
        let hash = blake3_file(copy.path).map_err(|source| PatchError::Io {
            context: format!("hashing base {}", copy.path.display()),
            source,
        })?;
        let mut buf = Vec::with_capacity(33);
        buf.push(1);
        buf.extend_from_slice(&hash);
        buf
    } else {
        vec![0]
    };
    parts.push(tlk_digest);

    // 3. Profile & virtual layer order
    if let Some(mount) = mount {
        parts.push(mount.profile.digest().to_vec());
        let content_digest = mount.content_digest().map_err(|source| PatchError::Io {
            context: "computing profile content digest".to_string(),
            source,
        })?;
        let mut buf = Vec::with_capacity(33);
        match content_digest {
            Some(d) => {
                buf.push(1);
                buf.extend_from_slice(&d);
            }
            None => buf.push(0),
        }
        parts.push(buf);
    } else {
        parts.push(b"no-profile".to_vec());
    }

    // 4. Ordered mod chain: deterministic mod tree digest + selected namespace canonical tuple
    for step in steps {
        let ns = select_namespace(step.mod_root, step.selector)?;
        mod_names.push(ns.name.clone());

        let mod_idx = DirIndex::build(step.mod_root).map_err(|source| PatchError::Io {
            context: format!("indexing mod dir {}", step.mod_root.display()),
            source,
        })?;
        let mut tree_hasher = blake3::Hasher::new();
        for (rel, path) in mod_idx.iter() {
            let name = rel.rsplit('/').next().unwrap_or(rel);
            if vfs::system_file(name) {
                continue;
            }
            let file_hash = blake3_file(path).map_err(|source| PatchError::Io {
                context: format!("hashing mod file {}", path.display()),
                source,
            })?;
            tree_hasher.update(&(rel.len() as u64).to_le_bytes());
            tree_hasher.update(rel.as_bytes());
            tree_hasher.update(&file_hash);
        }
        parts.push(tree_hasher.finalize().as_bytes().to_vec());

        let (sec, name, ini, data_path) = ns.canonical_tuple();
        parts.push(sec.into_bytes());
        parts.push(name.into_bytes());
        parts.push(ini.into_bytes());
        parts.push(data_path.into_bytes());
    }

    Ok(parts)
}

fn verify_cached_manifest(cache_dir: &Path) -> Option<BTreeMap<String, usize>> {
    let manifest_path = cache_dir.join(MANIFEST_FILE);
    let content = fs::read_to_string(&manifest_path).ok()?;
    let mut lines = content.lines();
    if lines.next()? != MANIFEST_HEADER {
        return None;
    }
    let mut files_written = BTreeMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (expected_hex, rel) = line.split_once('\t')?;
        let file_path = cache_dir.join(rel);
        let meta = fs::metadata(&file_path).ok()?;
        let actual = blake3_file(&file_path).ok()?;
        let actual_hex = blake3::Hash::from_bytes(actual).to_hex();
        if actual_hex.as_str() != expected_hex {
            return None;
        }
        files_written.insert(rel.to_string(), meta.len() as usize);
    }
    Some(files_written)
}

fn touch_manifest(path: &Path) {
    if let Ok(file) = fs::File::options().append(true).open(path) {
        let _ = file.set_modified(std::time::SystemTime::now());
    }
}
