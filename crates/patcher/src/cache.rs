use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use store::{Key, Store};
use vfs::DirIndex;
use vfs::fingerprint::world_fingerprint;
use vfs::profile::blake3_file;

use crate::PatchError;
use crate::exec::{BaseWorld, ModStep, PatchReport, run_mods_resolved};
use crate::ini::{
    IniDoc, ResolvedNamespace, normalize_rel_path, safe_join_under, select_namespace,
};

/// Store kind for materialized virtual TSLPatcher outputs (`store::Store::superseded` compatible).
pub const VPATCH_STORE_KIND: &str = "vpatch-v2";
/// Content-hash format identifier fed into `store::Key::of`.
pub const VPATCH_KEY_FORMAT: &str = "kjk-vpatch-v2";

const OVERLAY_SUBDIR: &str = "files";
const META_FILE: &str = "meta.json";
// v4 rebuilds patches after fixing nested GFF lists, TypeId=ListIndex, and
// unprefixed directive keys.
const META_FORMAT: &str = "kjk-vpatch-meta-v4";
const STREAM_HASH_ALL_THRESHOLD: usize = 64;

static STAGE_SEQ: AtomicU64 = AtomicU64::new(0);

const STREAM_PREFIXES: &[&str] = &[
    "streammusic/",
    "streamsounds/",
    "streamwaves/",
    "streamvoice/",
    "movies/",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheMeta {
    format: String,
    files: BTreeMap<String, String>,
    report: PatchReport,
}

/// Result of materializing a virtual patch chain into `store::Store`.
#[derive(Debug, Clone)]
pub struct CachedPatch {
    pub dir: PathBuf,
    pub digest: Key,
    pub cache_hit: bool,
    pub report: PatchReport,
}

/// Computes the deterministic `store::Key` for `(base, steps)` and returns a
/// materialized virtual overlay directory from `store` (skipping re-execution on warm hit).
pub fn materialize_cached(
    store: &Store,
    base: &BaseWorld<'_>,
    steps: &[ModStep<'_>],
) -> Result<CachedPatch, PatchError> {
    let resolved_ns: Vec<ResolvedNamespace> = steps
        .iter()
        .map(|step| select_namespace(step.mod_root, step.selector))
        .collect::<Result<_, _>>()?;

    let key_bytes = compute_key_payload(store, base, &resolved_ns)?;
    let key_slices: Vec<&[u8]> = key_bytes.iter().map(Vec::as_slice).collect();
    let digest = Key::of(VPATCH_KEY_FORMAT, &key_slices);

    let entry_dir = store.path(VPATCH_STORE_KIND, &digest);
    let overlay_dir = entry_dir.join(OVERLAY_SUBDIR);
    let meta_path = entry_dir.join(META_FILE);

    if let Some(report) = verify_cached_entry(&overlay_dir, &meta_path) {
        touch_file(&meta_path);
        return Ok(CachedPatch {
            dir: overlay_dir,
            digest,
            cache_hit: true,
            report,
        });
    }

    let output = run_mods_resolved(base, &resolved_ns)?;

    let parent = entry_dir.parent().ok_or_else(|| {
        PatchError::InvalidPath(format!(
            "cache entry {} missing parent directory",
            entry_dir.display()
        ))
    })?;
    fs::create_dir_all(parent).map_err(|source| PatchError::Io {
        context: format!("creating cache parent {}", parent.display()),
        source,
    })?;

    let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let stage_dir = parent.join(format!(
        ".{}.{}-{}.kjk-tmp",
        digest.as_str(),
        std::process::id(),
        seq
    ));
    let stage_files = stage_dir.join(OVERLAY_SUBDIR);
    fs::create_dir_all(&stage_files).map_err(|source| PatchError::Io {
        context: format!("creating cache staging dir {}", stage_files.display()),
        source,
    })?;

    let write_res = (|| -> Result<(), PatchError> {
        let mut file_hashes = BTreeMap::new();
        for (rel, bytes) in &output.files {
            let target = safe_join_under(&stage_files, rel)?;
            if let Some(file_parent) = target.parent() {
                fs::create_dir_all(file_parent).map_err(|source| PatchError::Io {
                    context: format!("creating overlay subdir {}", file_parent.display()),
                    source,
                })?;
            }
            fs::write(&target, bytes).map_err(|source| PatchError::Io {
                context: format!("materializing cached patch file {}", target.display()),
                source,
            })?;
            let hex = blake3::hash(bytes).to_hex().to_string();
            file_hashes.insert(rel.clone(), hex);
        }

        let meta = CacheMeta {
            format: META_FORMAT.to_string(),
            files: file_hashes,
            report: output.report.clone(),
        };
        let meta_bytes =
            serde_json::to_vec(&meta).map_err(|err| PatchError::InvalidDirectiveValue {
                key: META_FILE.to_string(),
                value: err.to_string(),
            })?;
        fs::write(stage_dir.join(META_FILE), meta_bytes).map_err(|source| PatchError::Io {
            context: format!("writing cache metadata in {}", stage_dir.display()),
            source,
        })?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_dir_all(&stage_dir);
        return Err(err);
    }

    promote_stage_dir(&stage_dir, &entry_dir, &overlay_dir, &meta_path)?;

    Ok(CachedPatch {
        dir: overlay_dir,
        digest,
        cache_hit: false,
        report: output.report,
    })
}

fn promote_stage_dir(
    stage_dir: &Path,
    entry_dir: &Path,
    overlay_dir: &Path,
    meta_path: &Path,
) -> Result<(), PatchError> {
    let parent = entry_dir.parent().expect("entry_dir has parent");
    let mut last_err = None;
    for attempt in 0..4u64 {
        match fs::rename(stage_dir, entry_dir) {
            Ok(()) => return Ok(()),
            Err(err) => {
                // Another process may have finished materializing the exact same key first.
                if verify_cached_entry(overlay_dir, meta_path).is_some() {
                    let _ = fs::remove_dir_all(stage_dir);
                    return Ok(());
                }
                // Existing entry is corrupt or incomplete: move it aside atomically before retrying.
                if entry_dir.exists() {
                    let stale = parent.join(format!(
                        ".stale-{}-{}-{attempt}.kjk-tmp",
                        std::process::id(),
                        STAGE_SEQ.fetch_add(1, Ordering::Relaxed)
                    ));
                    if fs::rename(entry_dir, &stale).is_ok() {
                        let _ = fs::remove_dir_all(&stale);
                    }
                }
                last_err = Some(err);
            }
        }
    }
    let _ = fs::remove_dir_all(stage_dir);
    Err(PatchError::Io {
        context: format!("promoting cache entry {}", entry_dir.display()),
        source: last_err.expect("rename failed at least once"),
    })
}

fn compute_key_payload(
    store: &Store,
    base: &BaseWorld<'_>,
    steps: &[ResolvedNamespace],
) -> Result<Vec<Vec<u8>>, PatchError> {
    let mut parts: Vec<Vec<u8>> = Vec::new();

    // 0. Patcher version + format tag
    parts.push(VPATCH_KEY_FORMAT.as_bytes().to_vec());
    parts.push(env!("CARGO_PKG_VERSION").as_bytes().to_vec());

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

    // 2b. Covered `lips/` archives and stream folder paths/existence/digests
    let referenced_prefixes = collect_ini_path_hints(steps)?;
    let (lips_digest, stream_digest) = digest_lips_and_streams(base.index, &referenced_prefixes)?;
    parts.push(lips_digest);
    parts.push(stream_digest);

    // 3. Profile & virtual layer order (read directly from BaseWorld.mount)
    if let Some(mount) = base.mount {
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
    for ns in steps {
        let mod_idx = DirIndex::build(&ns.mod_root).map_err(|source| PatchError::Io {
            context: format!("indexing mod dir {}", ns.mod_root.display()),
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

fn collect_ini_path_hints(steps: &[ResolvedNamespace]) -> Result<BTreeSet<String>, PatchError> {
    let mut hints = BTreeSet::new();
    for ns in steps {
        let ini = IniDoc::from_file(&ns.resolved_ini_path)?;
        for sec in ini.sections() {
            for (k, v) in sec.entries() {
                let kl = k.to_ascii_lowercase();
                if kl == "!destination"
                    || kl == "!defaultdestination"
                    || kl == "required"
                    || sec.name.eq_ignore_ascii_case("installlist")
                {
                    for part in v.split([';', ',']) {
                        if let Ok(norm) = normalize_rel_path(part)
                            && !norm.is_empty()
                        {
                            hints.insert(norm);
                        }
                    }
                }
            }
        }
    }
    Ok(hints)
}

fn collect_lips_and_streams<'a>(
    prefix_label: &str,
    dir_idx: &'a DirIndex,
    lips: &mut Vec<(String, &'a Path)>,
    streams: &mut Vec<(String, &'a Path)>,
) {
    for (rel, path) in dir_idx.iter() {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        if vfs::system_file(name) {
            continue;
        }
        let key = if prefix_label.is_empty() {
            rel.to_string()
        } else {
            format!("{prefix_label}/{rel}")
        };
        if rel.starts_with("lips/") {
            lips.push((key, path));
        } else if STREAM_PREFIXES.iter().any(|p| rel.starts_with(p)) {
            streams.push((key, path));
        }
    }
}

fn digest_lips_and_streams(
    index: &DirIndex,
    hints: &BTreeSet<String>,
) -> Result<(Vec<u8>, Vec<u8>), PatchError> {
    let mut lips_files: Vec<(String, &Path)> = Vec::new();
    let mut stream_files: Vec<(String, &Path)> = Vec::new();

    collect_lips_and_streams("", index, &mut lips_files, &mut stream_files);
    for item in index.workshop() {
        let label = item.label();
        collect_lips_and_streams(&label, &item.files, &mut lips_files, &mut stream_files);
    }

    lips_files.sort_by(|a, b| a.0.cmp(&b.0));
    stream_files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut lips_hasher = blake3::Hasher::new();
    for (key, path) in lips_files {
        let hash = blake3_file(path).map_err(|source| PatchError::Io {
            context: format!("hashing lips file {}", path.display()),
            source,
        })?;
        lips_hasher.update(&(key.len() as u64).to_le_bytes());
        lips_hasher.update(key.as_bytes());
        lips_hasher.update(&hash);
    }

    let hash_all_streams = stream_files.len() <= STREAM_HASH_ALL_THRESHOLD;
    let mut stream_hasher = blake3::Hasher::new();
    for (key, path) in stream_files {
        stream_hasher.update(&(key.len() as u64).to_le_bytes());
        stream_hasher.update(key.as_bytes());

        let rel = vfs::resolver::in_folder(&key);
        let is_hinted = hints
            .iter()
            .any(|h| rel == h || rel.starts_with(&format!("{h}/")));

        if hash_all_streams || is_hinted {
            stream_hasher.update(&[1]);
            let hash = blake3_file(path).map_err(|source| PatchError::Io {
                context: format!("hashing stream file {}", path.display()),
                source,
            })?;
            stream_hasher.update(&hash);
        } else {
            stream_hasher.update(&[0]);
            let meta = fs::metadata(path).map_err(|source| PatchError::Io {
                context: format!("stat stream file {}", path.display()),
                source,
            })?;
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0u128, |d| d.as_nanos());
            stream_hasher.update(&meta.len().to_le_bytes());
            stream_hasher.update(&modified.to_le_bytes());
        }
    }

    Ok((
        lips_hasher.finalize().as_bytes().to_vec(),
        stream_hasher.finalize().as_bytes().to_vec(),
    ))
}

fn read_meta(meta_path: &Path) -> Option<CacheMeta> {
    let meta: CacheMeta = serde_json::from_slice(&fs::read(meta_path).ok()?).ok()?;
    (meta.format == META_FORMAT).then_some(meta)
}

/// The report of the cached patch whose output is the folder `overlay_dir`
/// (`CachedPatch::dir`), as `materialize_cached` stored it. It is `None`
/// when the folder is no cached patch output, or when its record is from an
/// older format.
pub fn cached_report(overlay_dir: &Path) -> Option<PatchReport> {
    read_meta(&overlay_dir.parent()?.join(META_FILE)).map(|meta| meta.report)
}

fn verify_cached_entry(overlay_dir: &Path, meta_path: &Path) -> Option<PatchReport> {
    if !overlay_dir.is_dir() {
        return None;
    }
    let meta = read_meta(meta_path)?;

    let disk_idx = DirIndex::build(overlay_dir).ok()?;
    let mut disk_files: BTreeSet<&str> = BTreeSet::new();
    for (rel, _) in disk_idx.iter() {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        if !vfs::system_file(name) {
            disk_files.insert(rel);
        }
    }

    if disk_files.len() != meta.files.len() {
        return None;
    }
    for (rel, expected_hex) in &meta.files {
        if !disk_files.contains(rel.as_str()) {
            return None;
        }
        let file_path = safe_join_under(overlay_dir, rel).ok()?;
        let actual = blake3_file(&file_path).ok()?;
        let actual_hex = blake3::Hash::from_bytes(actual).to_hex();
        if actual_hex.as_str() != expected_hex {
            return None;
        }
    }

    Some(meta.report)
}

fn touch_file(path: &Path) {
    if let Ok(file) = fs::File::options().append(true).open(path) {
        let _ = file.set_modified(std::time::SystemTime::now());
    }
}
