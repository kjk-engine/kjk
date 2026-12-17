"""Packs Astra tasks into zip files that the owner can hand over as they are.

Each task folder holds a `brief.md` and a `send/` folder. The brief starts with
notes for the owner, then a line with only `---`, then the prompt for Astra.
Each zip holds one folder named after the task, with these files:
- `PROMPT.txt`, the text to paste into Astra;
- `README.txt`, the steps and the owner's notes, with the full path of the
  folder where Astra's answer goes;
- `attachments/`, every file of `send/`.

Usage:
    python astra_pack.py <task folder> [<task folder> ...] --out <folder>
"""

from __future__ import annotations

import argparse
import re
import sys
import zipfile
from pathlib import Path


def split_brief(text: str) -> tuple[str, str]:
    lines = text.splitlines()
    if "---" not in lines:
        raise ValueError("the brief has no line with only ---")
    cut = lines.index("---")
    return "\n".join(lines[:cut]).strip(), "\n".join(lines[cut + 1:]).strip()


def readme(task: Path, notes: str, attachments: list[Path]) -> str:
    returned = (task / "returned").resolve()

    def full_path(match: re.Match) -> str:
        rest = match.group(1).replace("/", "\\")
        return f"`{returned}\\{rest}`" if rest else f"`{returned}\\`"

    notes = re.sub(r"`returned/([^`]*)`", full_path, notes)
    notes = notes.replace("in `send/`", "in the attachments folder")
    notes = notes.replace("from `send/`", "from the attachments folder")
    notes = notes.replace("the text below", "the text in PROMPT.txt")
    notes = notes.replace("The orchestrator", "Claude")
    names = ", ".join(a.name for a in attachments)
    steps = [
        "How to run this task",
        "",
        "1. Start a new conversation with Astra.",
        "2. Paste the whole text of PROMPT.txt into it.",
        f"3. Attach all {len(attachments)} files in the attachments folder: {names}.",
        f"4. Save Astra's answer in this folder: {returned}",
        "   The notes below give the file names to use.",
        "5. Tell Claude that the answer is there.",
        "",
        "Notes from the brief",
        "",
        notes,
    ]
    return "\n".join(steps)


def pack(task: Path, out: Path) -> Path:
    brief = (task / "brief.md").read_text(encoding="utf-8")
    notes, prompt = split_brief(brief)
    attachments = sorted(p for p in (task / "send").iterdir() if p.is_file())
    if not attachments:
        raise ValueError(f"{task.name} has nothing in send/")
    out.mkdir(parents=True, exist_ok=True)
    target = out / f"astra-{task.name}.zip"
    with zipfile.ZipFile(target, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        archive.writestr(f"{task.name}/PROMPT.txt", prompt.replace("\n", "\r\n") + "\r\n")
        archive.writestr(f"{task.name}/README.txt", readme(task, notes, attachments).replace("\n", "\r\n") + "\r\n")
        for path in attachments:
            archive.write(path, f"{task.name}/attachments/{path.name}")
    return target


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("tasks", nargs="+", help="task folders, each with brief.md and send/")
    parser.add_argument("--out", required=True, help="folder for the zip files")
    args = parser.parse_args()
    for task in args.tasks:
        target = pack(Path(task).resolve(), Path(args.out).resolve())
        with zipfile.ZipFile(target) as archive:
            names = archive.namelist()
        print(f"{target} ({target.stat().st_size / 1e6:.1f} MB, {len(names)} files)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
