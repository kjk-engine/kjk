#!/usr/bin/env python3
"""Marker-based mtime synchronization and pruning for GitHub Actions Cargo target caches.

Why this exists:
- `Swatinem/rust-cache` strips all local path crates (`third_party/*` and
  `crates/*`) and everything downstream (`wgpu`, `bevy_render`, `bevy_pbr`,
  `bevy_egui`, `bevy`).
- Caching `target/` directly with `actions/cache` preserves those crates, but
  fresh git checkouts reset every file's mtime to `now`, which causes Cargo to
  treat every path crate as dirty.
- Restoring git commit dates is unsafe across merge commits and rebases because
  a newly merged PR file can carry an older commit date than the cached build.

Instead, we track the exact commit SHA (`target/.cache-sha`) and per-file
mtimes (`target/.cache-mtimes.json`) that produced the cached `target/`:
1. `prepare`: set all git-tracked files to their recorded mtime (default
   2000-01-01T00:00:00Z), then touch every file in `git diff <cache-sha> HEAD`
   to `now` (strictly greater than every recorded mtime).
2. `finalize`: record `HEAD` and updated mtimes, then prune `incremental/`,
   `tmp/`, `.pdb`, and unneeded executables to stay well under GitHub's 10 GB
   repository cache limit.
3. `prune-remote`: delete superseded `target-<key>-<os>-<arch>-*` cache entries
   after saving on `main` so only one entry per job remains.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import stat
import subprocess
import sys
import time
from pathlib import Path

BASE_MTIME_NS = 946_684_800 * 1_000_000_000  # 2000-01-01T00:00:00Z
SHA_FILE = ".cache-sha"
MTIMES_FILE = ".cache-mtimes.json"
PENDING_MTIMES_FILE = ".cache-mtimes.pending.json"


def run_git(args: list[str]) -> bytes:
    return subprocess.run(["git", *args], check=True, capture_output=True).stdout


def tracked_files() -> list[str]:
    raw = run_git(["ls-files", "-z"])
    return [p.decode("utf-8", errors="surrogateescape") for p in raw.split(b"\0") if p]


def set_mtime_ns(path: Path, mtime_ns: int) -> None:
    try:
        if path.is_symlink() or not path.exists():
            return
        os.utime(path, ns=(mtime_ns, mtime_ns))
    except OSError:
        pass


def sync_dir_mtimes(file_mtimes: dict[str, int], extra_dirty_paths: set[str], now_ns: int) -> None:
    """Propagate file mtimes to parent directories so build.rs `rerun-if-changed=<dir>` matches."""
    dir_mtimes: dict[Path, int] = {}
    for rel, mtime_ns in file_mtimes.items():
        cur = Path(rel).parent
        while cur != Path(".") and str(cur):
            prev = dir_mtimes.get(cur)
            if prev is None or mtime_ns > prev:
                dir_mtimes[cur] = mtime_ns
            cur = cur.parent
    for rel in extra_dirty_paths:
        cur = Path(rel).parent
        while cur != Path(".") and str(cur):
            dir_mtimes[cur] = now_ns
            cur = cur.parent
    # Set deepest directories first.
    for d in sorted(dir_mtimes.keys(), key=lambda p: len(p.parts), reverse=True):
        if d.is_dir() and not d.is_symlink():
            set_mtime_ns(d, dir_mtimes[d])


def cmd_prepare(target_dir: Path) -> int:
    target_dir.mkdir(parents=True, exist_ok=True)
    sha_path = target_dir / SHA_FILE
    mtimes_path = target_dir / MTIMES_FILE
    pending_path = target_dir / PENDING_MTIMES_FILE

    files = tracked_files()
    cache_sha: str | None = None
    if sha_path.is_file():
        candidate = sha_path.read_text(encoding="utf-8").strip()
        if candidate:
            ok = subprocess.run(
                ["git", "cat-file", "-e", f"{candidate}^{{commit}}"],
                capture_output=True,
            ).returncode == 0
            if ok:
                cache_sha = candidate

    if cache_sha is None:
        # Cold build (or unknown parent commit): normalize all tracked files
        # and their parent directories to BASE_MTIME_NS so the first saved
        # cache has uniform fingerprints (including build.rs dir watches).
        file_mtimes: dict[str, int] = {}
        for rel in files:
            set_mtime_ns(Path(rel), BASE_MTIME_NS)
            file_mtimes[rel] = BASE_MTIME_NS
        sync_dir_mtimes(file_mtimes, set(), BASE_MTIME_NS)
        pending_path.write_text("{}\n", encoding="utf-8")
        print(f"target-cache: cold prepare ({len(files)} files + dirs normalized to base epoch)")
        return 0

    recorded: dict[str, int] = {}
    if mtimes_path.is_file():
        try:
            data = json.loads(mtimes_path.read_text(encoding="utf-8"))
            if isinstance(data, dict):
                recorded = {str(k): int(v) for k, v in data.items()}
        except (OSError, ValueError):
            recorded = {}

    # Restore exact mtimes that the cached Cargo fingerprints expect.
    file_mtimes = {}
    for rel in files:
        t = recorded.get(rel, BASE_MTIME_NS)
        set_mtime_ns(Path(rel), t)
        file_mtimes[rel] = t

    # Touch every file differing between cache_sha and HEAD (plus any local edits).
    diff_raw = run_git(["diff", "--name-only", "-z", cache_sha, "HEAD"])
    changed = {p.decode("utf-8", errors="surrogateescape") for p in diff_raw.split(b"\0") if p}
    status_raw = run_git(["status", "--porcelain", "-z", "--untracked-files=no"])
    for entry in status_raw.split(b"\0"):
        if len(entry) > 3:
            changed.add(entry[3:].decode("utf-8", errors="surrogateescape"))

    max_recorded = max(recorded.values(), default=BASE_MTIME_NS)
    now_ns = max(time.time_ns(), max_recorded + 1_000_000_000)

    tracked_set = set(files)
    # Drop entries for deleted files.
    next_recorded = {k: v for k, v in recorded.items() if k in tracked_set and v != BASE_MTIME_NS}

    touched = 0
    deleted_paths: set[str] = set()
    for rel in sorted(changed):
        p = Path(rel)
        if p.exists() and not p.is_symlink():
            set_mtime_ns(p, now_ns)
            file_mtimes[rel] = now_ns
            if rel in tracked_set:
                next_recorded[rel] = now_ns
            touched += 1
        else:
            next_recorded.pop(rel, None)
            deleted_paths.add(rel)

    sync_dir_mtimes(file_mtimes, deleted_paths, now_ns)

    pending_path.write_text(json.dumps(next_recorded, sort_keys=True) + "\n", encoding="utf-8")
    print(
        f"target-cache: warm prepare from {cache_sha[:10]} "
        f"({len(files)} tracked, {touched} touched)"
    )
    return 0


def is_removable_dep_binary(path: Path) -> bool:
    name = path.name
    if name.endswith(".pdb"):
        return True
    if name.endswith(".exe"):
        return True
    # On Unix, library artifacts end with .rlib/.rmeta/.so/.dylib/.a/.d/.o.
    # Final linked test/bin executables in deps/ have no dot in their filename.
    if "." not in name:
        try:
            mode = path.lstat().st_mode
            if stat.S_ISREG(mode) and (mode & (stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)):
                return True
        except OSError:
            pass
    return False


def cmd_finalize(target_dir: Path, keep_test_bins: bool) -> int:
    if not target_dir.is_dir():
        print("target-cache: no target dir to finalize")
        return 0

    head = run_git(["rev-parse", "HEAD"]).decode("utf-8").strip()
    (target_dir / SHA_FILE).write_text(head + "\n", encoding="utf-8")

    pending = target_dir / PENDING_MTIMES_FILE
    mtimes = target_dir / MTIMES_FILE
    if pending.is_file():
        pending.replace(mtimes)

    removed_bytes = 0

    def rm_tree(p: Path) -> None:
        nonlocal removed_bytes
        if not p.exists():
            return
        for root, _dirs, fnames in os.walk(p):
            for fn in fnames:
                try:
                    removed_bytes += (Path(root) / fn).lstat().st_size
                except OSError:
                    pass
        shutil.rmtree(p, ignore_errors=True)

    def rm_file(p: Path) -> None:
        nonlocal removed_bytes
        try:
            removed_bytes += p.lstat().st_size
            p.unlink()
        except OSError:
            pass

    rm_tree(target_dir / "tmp")

    for profile_dir in target_dir.iterdir():
        if not profile_dir.is_dir() or profile_dir.name.startswith("."):
            continue
        rm_tree(profile_dir / "incremental")
        rm_tree(profile_dir / "examples")
        # Remove top-level compiled binaries, .d, .pdb in target/<profile>/
        # (never touch deps/, .fingerprint/, build/, or copied runtime libs like
        # libsteam_api.so / steam_api64.dll).
        for item in profile_dir.iterdir():
            if item.is_file() or item.is_symlink():
                if item.suffix in {".so", ".dll", ".dylib"}:
                    continue
                rm_file(item)

        deps_dir = profile_dir / "deps"
        if deps_dir.is_dir():
            for item in deps_dir.iterdir():
                if not item.is_file():
                    continue
                if item.name.endswith(".pdb"):
                    rm_file(item)
                elif not keep_test_bins and is_removable_dep_binary(item):
                    rm_file(item)

    print(
        f"target-cache: finalized at {head[:10]} "
        f"(pruned {removed_bytes / (1024 * 1024):.1f} MB, keep_test_bins={keep_test_bins})"
    )
    return 0


def cmd_prune_remote(repo: str, prefix: str, keep_key: str) -> int:
    # Query caches matching prefix and delete superseded entries.
    res = subprocess.run(
        ["gh", "api", "--paginate", f"repos/{repo}/actions/caches?key={prefix}"],
        capture_output=True,
        text=True,
    )
    if res.returncode != 0:
        print(f"target-cache: prune-remote skipped ({res.stderr.strip()})", file=sys.stderr)
        return 0

    caches = []
    # --paginate can emit concatenated JSON objects; parse line/object safely.
    decoder = json.JSONDecoder()
    text = res.stdout.strip()
    idx = 0
    while idx < len(text):
        while idx < len(text) and text[idx].isspace():
            idx += 1
        if idx >= len(text):
            break
        obj, idx = decoder.raw_decode(text, idx)
        caches.extend(obj.get("actions_caches", []))

    deleted = 0
    freed = 0
    for c in caches:
        key = c.get("key", "")
        cid = c.get("id")
        if not key.startswith(prefix) or key == keep_key or cid is None:
            continue
        del_res = subprocess.run(
            ["gh", "api", "-X", "DELETE", f"repos/{repo}/actions/caches/{cid}"],
            capture_output=True,
            text=True,
        )
        if del_res.returncode == 0:
            deleted += 1
            freed += int(c.get("size_in_bytes", 0))

    print(
        f"target-cache: pruned {deleted} superseded cache(s) for prefix {prefix!r} "
        f"({freed / (1024 * 1024):.1f} MB freed)"
    )
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_prep = sub.add_parser("prepare")
    p_prep.add_argument("--target-dir", default="target")

    p_fin = sub.add_parser("finalize")
    p_fin.add_argument("--target-dir", default="target")
    p_fin.add_argument("--keep-test-bins", action="store_true")

    p_prune = sub.add_parser("prune-remote")
    p_prune.add_argument("--repo", required=True)
    p_prune.add_argument("--prefix", required=True)
    p_prune.add_argument("--keep-key", required=True)

    args = parser.parse_args()
    if args.cmd == "prepare":
        return cmd_prepare(Path(args.target_dir))
    if args.cmd == "finalize":
        return cmd_finalize(Path(args.target_dir), args.keep_test_bins)
    if args.cmd == "prune-remote":
        return cmd_prune_remote(args.repo, args.prefix, args.keep_key)
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
