"""Copy a character's original models and textures out of the KOTOR 1 install.

The script reads the install with the game's precedence (kotor_archives.py)
and never writes into it. For Bastila it writes these files to the output
folder:
- the models p_bastilabb, p_bastilabb02 and p_bastilah, each as MDL and MDX;
- the supermodel s_female03;
- the textures p_bastilabb01 and p_bastilah04, as the TPC file the game reads
  and as a TGA file;
- appearance.2da and heads.2da, for reference;
- sources.json, which names the archive each file came from.

Usage:
    python extract.py --out context/bastila-next-gen/original
    python extract.py --k1 "C:/Games/swkotor" --out ... --model p_bastilabb --texture p_bastilabb01
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import kotor_archives  # noqa: E402
import mdl as mdl_reader  # noqa: E402
import tpc  # noqa: E402

BASTILA_MODELS = ["p_bastilabb", "p_bastilabb02", "p_bastilah", "s_female03"]
BASTILA_TEXTURES = ["p_bastilabb01", "p_bastilah04"]
TABLES = ["appearance", "heads"]

STEAM_DEFAULT = Path("C:/Program Files (x86)/Steam/steamapps/common/swkotor")


def find_k1(given: str | None) -> Path:
    """The KOTOR 1 install: the argument, else KJK_KOTOR1, else the .env file, else Steam's default folder."""
    if given:
        return Path(given)
    if os.environ.get("KJK_KOTOR1"):
        return Path(os.environ["KJK_KOTOR1"])
    for parent in Path(__file__).resolve().parents:
        env = parent / ".env"
        if env.is_file():
            for line in env.read_text(encoding="utf-8", errors="replace").splitlines():
                if line.startswith("KJK_KOTOR1=") and line.split("=", 1)[1].strip():
                    return Path(line.split("=", 1)[1].strip())
    return STEAM_DEFAULT


def inside(child: Path, parent: Path) -> bool:
    try:
        child.resolve().relative_to(parent.resolve())
        return True
    except ValueError:
        return False


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--k1", help="the KOTOR 1 install folder")
    parser.add_argument("--out", required=True, help="the folder the files go to")
    parser.add_argument("--model", action="append", help="a model to copy (repeatable); Bastila's by default")
    parser.add_argument("--texture", action="append", help="a texture to copy (repeatable); Bastila's by default")
    args = parser.parse_args()

    install_root = find_k1(args.k1)
    out = Path(args.out)
    if inside(out, install_root):
        print(f"refusing to write into the game install: {out}", file=sys.stderr)
        return 2
    out.mkdir(parents=True, exist_ok=True)
    install = kotor_archives.Install(install_root)
    sources: dict[str, dict] = {"install": str(install_root), "files": {}}
    missing = []

    def copy(resref: str, ext: str) -> Path | None:
        entry = install.find(resref, ext)
        if entry is None:
            missing.append(f"{resref}.{ext}")
            return None
        target = out / f"{resref}.{ext}"
        target.write_bytes(entry.read())
        copies = install.all_copies(resref, ext)
        sources["files"][target.name] = {
            "from": entry.source,
            "bytes": target.stat().st_size,
            "other_copies": [c.source for c in copies if c is not entry],
        }
        print(f"{target.name}\t{target.stat().st_size} bytes\tfrom {entry.source}")
        return target

    for model in args.model or BASTILA_MODELS:
        copy(model, "mdl")
        copy(model, "mdx")
        mdl_path = out / f"{model}.mdl"
        if mdl_path.exists() and (out / f"{model}.mdx").exists():
            loaded = mdl_reader.load(mdl_path)
            sources["files"][mdl_path.name]["supermodel"] = loaded.supermodel
            sources["files"][mdl_path.name]["nodes"] = len(loaded.nodes)

    for texture in args.texture or BASTILA_TEXTURES:
        tpc_path = copy(texture, "tpc")
        tga_entry = install.find(texture, "tga")
        if tga_entry is not None and (tpc_path is None or tga_entry.source == "override"):
            copy(texture, "tga")
            continue
        if tpc_path is None:
            continue
        txi_entry = install.find(texture, "txi")
        if txi_entry is not None:
            copy(texture, "txi")
        decoded = tpc.read_tpc(tpc_path)
        tga_path = out / f"{texture}.tga"
        # TPC rows are stored from the bottom of the picture up, as in a default TGA.
        tpc.write_tga(tga_path, decoded.rgba, alpha=decoded.format in ("dxt5", "rgba", "bgra"), top_down=False)
        sources["files"][tga_path.name] = {
            "from": f"decoded from {tpc_path.name}",
            "format": decoded.format,
            "size": [decoded.width, decoded.height],
            "mips": decoded.mip_count,
            "txi": decoded.txi,
        }
        print(f"{tga_path.name}\t{decoded.width}x{decoded.height} {decoded.format}, {decoded.mip_count} mips")

    for table in TABLES:
        copy(table, "2da")

    (out / "sources.json").write_text(json.dumps(sources, indent=2), encoding="utf-8")
    if missing:
        print("not found: " + ", ".join(missing), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
