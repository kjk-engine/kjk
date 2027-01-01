#!/usr/bin/env python3
"""Classify changed files on a PR into sound CI execution flags.

Uses `cargo metadata --no-deps` for exact workspace dependency & reverse-
dependency closures, plus the out-of-crate built-in asset map from
`crates/launcher/stamp.rs`. Fails safe to running everything on any unknown
path or global configuration change.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

# Mirrors `BUILT_IN` in `crates/launcher/stamp.rs`: out-of-crate files that
# workspace crates embed via `include_str!` / `include_bytes!` / `build.rs`.
BUILT_IN_MAP: list[tuple[str, list[str]]] = [
    ("data/clip/", ["collision_odyssey"]),
    ("data/duel_stances.toml", ["game"]),
    ("data/lights/", ["game", "game_render", "kjk", "kjk_studio", "approved_tests"]),
    ("tools/light-kinds/canon/", ["kjk"]),
    ("data/loose/", ["loose_wear"]),
    ("data/trust_ring.toml", ["record"]),
    ("data/rules/", ["rules"]),
    ("data/encounters/", ["session"]),
    ("data/levels_k1.txt", ["session"]),
    ("data/links/", ["session"]),
    ("bumps/", ["sim", "approved_tests"]),
    ("data/ai_generic_scripts.txt", ["sim"]),
    ("data/ai_kept_scripts.txt", ["sim"]),
    ("data/duel_bosses.txt", ["sim_world"]),
    ("data/duel_skilled.txt", ["sim_world"]),
    ("data/ui/", ["ui"]),
]

# Patched third-party crates under `third_party/` (not workspace members).
THIRD_PARTY_MAP: list[tuple[str, list[str]]] = [
    ("third_party/bevy_shader/", ["approved_tests", "game_render", "kjk", "launcher", "kjk_studio", "studio"]),
    ("third_party/bevy_render/", ["game", "game_render", "kjk", "launcher", "kjk_studio", "studio"]),
    ("third_party/wgpu-core/", ["game", "game_render", "kjk", "launcher", "kjk_studio", "studio"]),
    ("third_party/wgpu-hal/", ["game", "game_render", "kjk", "launcher", "kjk_studio", "studio"]),
    ("third_party/sp-fidelity/", ["game", "kjk", "launcher"]),
    ("third_party/sp-fidelity-wgpu/", ["game", "kjk", "launcher"]),
    ("third_party/gilrs/", ["game", "kjk", "launcher", "kjk_studio", "studio"]),
    ("third_party/gilrs-core/", ["game", "kjk", "launcher", "kjk_studio", "studio"]),
    ("third_party/transform-gizmo/", ["kjk_studio", "studio"]),
    ("third_party/transform-gizmo-egui/", ["kjk_studio", "studio"]),
]

# Files that `approved_tests` (fast tests) reads on disk without a Cargo dep.
APPROVED_FAST_DISK_FILES: tuple[str, ...] = (
    "docs/",
    "samples/mods/",
    "samples/trials/",
    # The rest of `samples/projects/settlers/` is a crate.
    "samples/projects/frontier/",
    "samples/projects/gatelanes/",
    "samples/projects/wayfarers/",
    "samples/projects/settlers/mod/",
    "samples/projects/settlers/server.toml",
    ".github/workflows/release.yml",
    ".github/workflows/nexus-release.yml",
    ".github/nexus-upload.sh",
    "NOTICE",
    "LICENSE",
)

# The programs of the job `vehicles` in ci.yml.
VEHICLE_PROGRAMS: tuple[str, ...] = ("vehicle_probes", "settlers_host", "space_lab")

# Files that the sample projects and the examples in the modding guide read on disk.
MODDING_DISK_FILES: tuple[str, ...] = (
    "docs/modding-sdk/",
    "docs/VEHICLES.md",
    "docs/STAR-SYSTEMS.md",
    "docs/WASM.md",
    "samples/projects/",
)

GLOBAL_TRIGGER_FILES: tuple[str, ...] = (
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    ".cargo/",
    ".github/workflows/ci.yml",
    ".github/scripts/",
    ".github/actions/",
)


def run_git(args: list[str]) -> str:
    res = subprocess.run(["git", *args], check=True, capture_output=True, text=True)
    return res.stdout


def changed_files(base: str | None) -> list[str]:
    # On PR merge commits created by GitHub Actions, HEAD^1 is the target branch
    # and HEAD^2 is the PR branch head.
    has_second_parent = (
        subprocess.run(
            ["git", "rev-parse", "--verify", "-q", "HEAD^2"],
            capture_output=True,
        ).returncode
        == 0
    )
    if has_second_parent:
        diff_base = "HEAD^1"
    elif base:
        diff_base = run_git(["merge-base", base, "HEAD"]).strip()
    else:
        diff_base = "HEAD~1"
    raw = run_git(["diff", "--name-only", "-z", diff_base, "HEAD"])
    return [p for p in raw.split("\0") if p]


def closure_of(seeds: set[str], deps: dict[str, set[str]]) -> set[str]:
    """`seeds` and everything that they reach in `deps`."""
    closure: set[str] = set()
    stack = list(seeds)
    while stack:
        cur = stack.pop()
        if cur in closure:
            continue
        closure.add(cur)
        stack.extend(deps.get(cur, ()))
    return closure


def load_workspace_graph() -> tuple[dict[str, str], dict[str, set[str]], set[str], set[str]]:
    """Returns (dir_to_pkg, rev_deps, approved_default_closure, vehicle_closure)."""
    env = os.environ.copy()
    # Prefer an already-installed default toolchain so the fast `scope` job
    # does not spend ~10s downloading rust-toolchain.toml components just to
    # run `cargo metadata --no-deps`.
    if "RUSTUP_TOOLCHAIN" not in env:
        probe = subprocess.run(["rustup", "default"], capture_output=True, text=True)
        if probe.returncode == 0 and probe.stdout.strip():
            env["RUSTUP_TOOLCHAIN"] = probe.stdout.strip().split()[0]
    res = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        capture_output=True,
        text=True,
        env=env,
    )
    if res.returncode != 0:
        res = subprocess.run(
            ["cargo", "metadata", "--no-deps", "--format-version", "1"],
            check=True,
            capture_output=True,
            text=True,
        )
    raw = res.stdout
    meta = json.loads(raw)
    root = Path(meta["workspace_root"]).resolve()
    members = set(meta["workspace_members"])

    dir_to_pkg: dict[str, str] = {}
    deps: dict[str, set[str]] = {}
    # Without the dependencies that only tests and examples have.
    build_deps: dict[str, set[str]] = {}
    rev_deps: dict[str, set[str]] = {}
    approved_direct_default: set[str] = set()

    for pkg in meta["packages"]:
        if pkg["id"] not in members:
            continue
        name = pkg["name"]
        pkg_dir = Path(pkg["manifest_path"]).resolve().parent.relative_to(root).as_posix()
        dir_to_pkg[pkg_dir + "/"] = name
        deps.setdefault(name, set())
        rev_deps.setdefault(name, set())

    pkg_names = set(deps.keys())
    for pkg in meta["packages"]:
        if pkg["id"] not in members:
            continue
        name = pkg["name"]
        for dep in pkg["dependencies"]:
            dname = dep["name"]
            if dep.get("path") and dname in pkg_names:
                deps[name].add(dname)
                if dep.get("kind") != "dev":
                    build_deps.setdefault(name, set()).add(dname)
                rev_deps[dname].add(name)
                if name == "approved_tests" and not dep.get("optional", False):
                    approved_direct_default.add(dname)

    # Transitive default-feature dependency closure of `approved_tests`.
    approved_default_closure = closure_of(approved_direct_default, deps)
    vehicle_closure = closure_of(set(VEHICLE_PROGRAMS), build_deps)
    return dir_to_pkg, rev_deps, approved_default_closure, vehicle_closure


def all_true(run_relay_signal: bool = True) -> dict[str, bool]:
    return {
        "run_clippy": True,
        "run_launcher_matrix": True,
        "run_studio_clippy": True,
        "run_approved_tests": True,
        "run_heavy_tests": True,
        "run_bevy_shader_tests": True,
        "run_cargo_deny": True,
        "run_relay_signal": run_relay_signal,
        "run_vehicle_checks": True,
        "run_modding_checks": True,
    }


def classify(files: list[str]) -> dict[str, bool]:
    if not files:
        return all_true()

    dir_to_pkg, rev_deps, approved_default_closure, vehicle_closure = load_workspace_graph()
    # Longest prefix first so nested directories match accurately.
    dir_prefixes = sorted(dir_to_pkg.items(), key=lambda kv: len(kv[0]), reverse=True)

    changed_crates: set[str] = set()
    flags = {
        "run_clippy": False,
        "run_launcher_matrix": False,
        "run_studio_clippy": False,
        "run_approved_tests": False,
        "run_heavy_tests": False,
        "run_bevy_shader_tests": False,
        "run_cargo_deny": False,
        "run_relay_signal": False,
        "run_vehicle_checks": False,
        "run_modding_checks": False,
    }
    approved_tests_heavy_touched = False

    for path in files:
        # Global build/CI triggers fail safe to everything.
        if any(path == g or path.startswith(g) for g in GLOBAL_TRIGGER_FILES):
            out = all_true(run_relay_signal=any(p.startswith("services/relay-signal/") for p in files))
            return out

        if path == "deny.toml" or path.endswith("/Cargo.toml"):
            flags["run_cargo_deny"] = True

        if path == "deny.toml":
            continue

        if path.startswith("services/relay-signal/"):
            flags["run_relay_signal"] = True
            continue

        if path.startswith("site/"):
            continue

        if any(path == p or path.startswith(p) for p in MODDING_DISK_FILES):
            flags["run_modding_checks"] = True

        if path.endswith(".md") or any(path == p or path.startswith(p) for p in APPROVED_FAST_DISK_FILES):
            flags["run_approved_tests"] = True
            continue

        # Workspace crates
        matched_crate: str | None = None
        for prefix, pkg in dir_prefixes:
            if path.startswith(prefix):
                matched_crate = pkg
                break
        if matched_crate is not None:
            changed_crates.add(matched_crate)
            flags["run_clippy"] = True
            flags["run_approved_tests"] = True
            if matched_crate == "approved_tests":
                if (
                    path == "crates/approved_tests/Cargo.toml"
                    or path == "crates/approved_tests/tests/approved.rs"
                    or path.startswith("crates/approved_tests/src/")
                ):
                    approved_tests_heavy_touched = True
            continue

        # Out-of-crate built-in assets from stamp.rs
        matched_builtin = False
        for prefix, owners in BUILT_IN_MAP:
            if path == prefix or path.startswith(prefix):
                changed_crates.update(owners)
                flags["run_clippy"] = True
                flags["run_approved_tests"] = True
                if "approved_tests" in owners or any(o in approved_default_closure for o in owners):
                    approved_tests_heavy_touched = True
                matched_builtin = True
                break
        if matched_builtin:
            continue

        if path.startswith("data/"):
            # Unmapped file under data/: conservative fallback to running heavy tests + clippy.
            flags["run_clippy"] = True
            flags["run_approved_tests"] = True
            flags["run_heavy_tests"] = True
            flags["run_launcher_matrix"] = True
            flags["run_studio_clippy"] = True
            flags["run_vehicle_checks"] = True
            continue

        # Patched third_party crates
        matched_tp = False
        for prefix, owners in THIRD_PARTY_MAP:
            if path.startswith(prefix):
                changed_crates.update(owners)
                flags["run_clippy"] = True
                flags["run_approved_tests"] = True
                if prefix == "third_party/bevy_shader/":
                    flags["run_bevy_shader_tests"] = True
                    approved_tests_heavy_touched = True
                matched_tp = True
                break
        if matched_tp:
            continue

        # Ignore other workflow files that do not affect ci.yml
        if path.startswith(".github/workflows/"):
            continue

        # Unknown path: fail safe to running all Rust checks & tests.
        return all_true(run_relay_signal=any(p.startswith("services/relay-signal/") for p in files))

    rev = closure_of(changed_crates, rev_deps)
    if "launcher" in rev:
        flags["run_launcher_matrix"] = True
    if "studio" in rev or "kjk_studio" in rev:
        flags["run_studio_clippy"] = True
    if approved_tests_heavy_touched or any(c in approved_default_closure for c in changed_crates):
        flags["run_heavy_tests"] = True
    if changed_crates & vehicle_closure:
        flags["run_vehicle_checks"] = True

    return flags


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--all", action="store_true", help="Enable all checks (push/dispatch).")
    parser.add_argument("--base", default=None, help="Base commit/ref for PR diff.")
    parser.add_argument("--github-output", default=os.environ.get("GITHUB_OUTPUT"))
    args = parser.parse_args()

    try:
        if args.all:
            flags = all_true(run_relay_signal=True)
            files = ["<all>"]
        else:
            files = changed_files(args.base)
            flags = classify(files)
    except Exception as exc:  # noqa: BLE001 - fail safe in CI
        print(f"ci-scope: falling back to full CI due to error: {exc}", file=sys.stderr)
        flags = all_true(run_relay_signal=True)
        files = ["<fallback>"]

    print(f"ci-scope: {len(files)} changed file(s) -> {json.dumps(flags, sort_keys=True)}")
    if args.github_output:
        with open(args.github_output, "a", encoding="utf-8") as out:
            for k, v in sorted(flags.items()):
                out.write(f"{k}={'true' if v else 'false'}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
