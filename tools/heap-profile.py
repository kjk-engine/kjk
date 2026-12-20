"""Sums a kjk Studio heap profile snapshot (crates/studio/src/heap_profile.rs).

    python3 tools/heap-profile.py BINARY SNAPSHOT [--depth N] [--top N]

BINARY is the kjk-studio program that wrote the snapshot. The script names
each call stack's functions with `atos`, then prints:

- the graphics card's resources by label (kind, label, count, MB);
- the heap by the first kjk function of each stack (the first frame, from
  the allocation up, in one of kjk's crates), with N levels of callers;
- the largest stacks, each with its kjk frames.

The heap figures are estimates: each sampled allocation stands for 256 KiB.
"""
import collections
import re
import subprocess
import sys

KJK = re.compile(
    r"^(<?)(kjk_|game|studio|vfs|ui|console|sim|collision|nav|area|look|surface|ground|flora|"
    r"water|impostor|odyssey|resources|formats|mdl|tpc|lip|bake|editor)"
)
SKIP = re.compile(r"heap_profile|alloc::|core::|std::|__rust|hashbrown|<alloc|<core|<std|<hashbrown")


def main():
    args = sys.argv[1:]
    depth = 1
    top = 40
    if "--depth" in args:
        at = args.index("--depth")
        depth = int(args[at + 1])
        del args[at:at + 2]
    if "--top" in args:
        at = args.index("--top")
        top = int(args[at + 1])
        del args[at:at + 2]
    binary, snapshot = args
    slide = 0
    gpu = []
    stacks = []
    head = {}
    for line in open(snapshot):
        parts = line.rstrip("\n").split("\t")
        if parts[0] == "gpu":
            gpu.append((parts[1], parts[2], int(parts[3]), int(parts[4])))
        elif parts[0] == "heap":
            frames = [int(x, 16) for x in parts[3].split(",") if x]
            stacks.append((int(parts[1]), int(parts[2]), frames))
        else:
            key, _, value = line.partition(" ")
            head[key] = value.strip()
    slide = int(head.get("slide", "0"), 16)
    load = 0x100000000 + slide
    addresses = sorted({a for _, _, frames in stacks for a in frames})
    names = {}
    for start in range(0, len(addresses), 4000):
        chunk = addresses[start:start + 4000]
        out = subprocess.run(
            ["atos", "-o", binary, "-l", hex(load)] + [hex(a) for a in chunk],
            capture_output=True, text=True, check=True,
        ).stdout.splitlines()
        out = [re.sub(r" \+ \d+$", "", re.sub(r" \(in [^)]*\)", "", name)) for name in out]
        # atos leaves Rust's v0 symbols mangled; Apple's c++filt reads them.
        out = subprocess.run(
            ["c++filt"], input="\n".join(out) + "\n", capture_output=True, text=True, check=True,
        ).stdout.splitlines()
        for address, name in zip(chunk, out):
            names[address] = re.sub(r"::h[0-9a-f]{16}", "", name)

    footprint = int(head.get("footprint", "0"))
    heap_total = sum(b for b, _, _ in stacks)
    gpu_total = sum(g[3] for g in gpu)
    mb = lambda b: b / 1048576
    print(f"snapshot at {head.get('seconds')} s: footprint {mb(footprint):,.0f} MB, "
          f"graphics card resources {mb(gpu_total):,.0f} MB, sampled heap {mb(heap_total):,.0f} MB")

    print("\nGraphics card resources by label (MB, count):")
    for kind, label, count, size in sorted(gpu, key=lambda g: -g[3])[:top]:
        print(f"  {mb(size):9,.1f}  {count:6}  {kind:22} {label}")
    by_kind = collections.Counter()
    for kind, _, _, size in gpu:
        by_kind[kind] += size
    for kind, size in by_kind.most_common():
        print(f"  total {kind}: {mb(size):,.0f} MB")

    def kjk_frames(frames):
        found = []
        for a in frames:
            name = names.get(a, hex(a))
            if "heap_profile" in name or "__rust_" in name:
                continue
            if SKIP.search(name) and not KJK.search(name):
                continue
            if KJK.search(name):
                found.append(name)
        return found

    sums = collections.Counter()
    for size, _, frames in stacks:
        found = kjk_frames(frames)
        key = " <- ".join(found[:depth]) if found else (names.get(frames[2], "?") if len(frames) > 2 else "?")
        sums[key] += size
    print(f"\nHeap by the first {depth} kjk function(s) of the stack (MB):")
    for key, size in sums.most_common(top):
        print(f"  {mb(size):9,.1f}  {key}")

    print("\nLargest stacks (MB, samples):")
    for size, count, frames in sorted(stacks, key=lambda s: -s[0])[:15]:
        found = kjk_frames(frames)
        print(f"  {mb(size):9,.1f}  {count:5}  " + " <- ".join(found[:6]))


main()
