"""Lists the baked lightmaps that come out much darker than the game's own,
and what a change of the bake did to them.

  python -I sweep.py <before.txt> [<after.txt>] [--under 0.6]

Each file is the output of `kjk lighting sweep <game> <module> <set>` for
every area of a game, each line led by the module's name. `<after.txt>` holds
only the areas that were baked again. A lightmap is listed when the mean
brightness it shows is under `--under` times the mean brightness of the
game's own lightmap of the same name (default 0.6). With an `<after.txt>` the
output says how many lightmaps were listed before and after, which left the
list, and how many lightmaps got brighter than they were, and by how much.
Exit code 1 when a lightmap is listed (after the change, with two files).
Exit code 2, with a message on the standard error, when an argument is missing
or wrong, or when a file cannot be read, is empty or holds a line that is not
a module followed by a line of `kjk lighting sweep`.
"""

import sys


class Unreadable(Exception):
    pass


def read(path):
    """Maps (module, lightmap name) to (module, stored, baked, ratio, texels).

    A line is the module's name followed by a line of `kjk lighting sweep`,
    which is `<name> stored <mean> baked <mean> ratio <ratio> texels <count>`.
    A line of `kjk lighting sweep` that says a picture is unreadable is
    skipped. Any other line, a file with no lightmap in it, and a file that
    cannot be opened raise `Unreadable`.
    """
    try:
        lines = open(path).read().splitlines()
    except OSError as error:
        raise Unreadable(f"{path}: cannot be read ({error.strerror})")
    maps = {}
    for number, line in enumerate(lines, 1):
        w = line.split()
        if not w:
            continue
        if len(w) == 4 and w[2] in ("stored", "baked") and w[3] == "unreadable":
            continue
        if len(w) == 9 and w[1] == "stored" and w[3] == "baked":
            raise Unreadable(
                f"{path}:{number}: the line has no module in front. "
                "Put the module's name before each line of `kjk lighting sweep`."
            )
        if len(w) != 10 or w[2] != "stored" or w[4] != "baked" or w[6] != "ratio" or w[8] != "texels":
            raise Unreadable(
                f"{path}:{number}: not a line of `<module> <name> stored <mean> baked <mean> ratio <ratio> texels <count>`"
            )
        if (w[0], w[1]) in maps:
            raise Unreadable(f"{path}:{number}: {w[1]} of {w[0]} is in the file twice")
        try:
            maps[(w[0], w[1])] = (w[0], float(w[3]), float(w[5]), float(w[7]), int(w[9]))
        except ValueError:
            raise Unreadable(f"{path}:{number}: a number in the line cannot be read")
    if not maps:
        raise Unreadable(f"{path}: holds no lightmap")
    return maps


def main(argv):
    usage = "usage: python -I sweep.py <before.txt> [<after.txt>] [--under 0.6]"
    under = 0.6
    if "--under" in argv:
        at = argv.index("--under")
        try:
            under = float(argv[at + 1])
        except (IndexError, ValueError):
            print(f"--under needs a number\n{usage}", file=sys.stderr)
            return 2
        del argv[at : at + 2]
    if not 1 <= len(argv) <= 2:
        print(usage, file=sys.stderr)
        return 2
    try:
        before = read(argv[0])
        after = read(argv[1]) if len(argv) > 1 else {}
    except Unreadable as error:
        print(f"sweep.py: {error}", file=sys.stderr)
        return 2
    listed = sorted((r[3], name, r[0], r[4]) for name, r in before.items() if r[3] < under and r[4] > 0)
    print(f"{len(before)} lightmaps swept, {len(listed)} under {under} of the game's own")
    if not after:
        for ratio, name, module, texels in listed:
            print(f"  {name[1]} ({module}) {ratio:.3f}, {texels} texels")
        return 1 if listed else 0
    common = [name for name in after if name in before]
    now = sorted((after[n][3], n, after[n][0], after[n][4]) for n in common if after[n][3] < under and after[n][4] > 0)
    was = [item for item in listed if item[1] in after]
    left = [item for item in was if item[1] not in {n for _, n, _, _ in now}]
    print(f"in the {len(common)} lightmaps baked again: {len(was)} were under {under}, {len(now)} are")
    print(f"  {len(left)} left the list")
    for ratio, name, module, texels in now:
        print(f"  still under: {name[1]} ({module}) {ratio:.3f} (was {before[name][3]:.3f}), {texels} texels")
    ups = [(after[n][2] / before[n][2], n) for n in common if before[n][2] > 0 and after[n][2] > before[n][2] * 1.01]
    downs = [n for n in common if before[n][2] > 0 and after[n][2] < before[n][2] * 0.99]
    print(f"{len(ups)} of the {len(common)} got brighter by more than 1%, {len(downs)} got darker by more than 1%")
    if ups:
        ratios = sorted(r for r, _ in ups)
        print(f"  brighter by a median of {100 * (ratios[len(ratios) // 2] - 1):.0f}%, at most {100 * (ratios[-1] - 1):.0f}%")
    fine = [n for n in common if before[n][3] >= under]
    fine_up = [n for n in fine if after[n][2] > before[n][2] * 1.01]
    over = [n for n in fine if before[n][3] <= 1.0 < after[n][3]]
    print(f"of the {len(fine)} that were not under {under}: {len(fine_up)} got brighter, {len(over)} went from at most the game's own to over it")
    for n in over:
        print(f"  over: {n[1]} ({before[n][0]}) {before[n][3]:.3f} to {after[n][3]:.3f}")
    return 1 if now else 0


sys.exit(main(sys.argv[1:]))
