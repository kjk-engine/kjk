"""Where the reel finds its data. None of it is in this repository, because it has files and voices of the game.

The places stand in `places.json` beside this file, or in the file that KJK_REEL_PLACES names. README.md lists them."""
import json, os
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
FILE = Path(os.environ.get('KJK_REEL_PLACES') or HERE / 'places.json')
_SET = json.loads(FILE.read_text(encoding='utf8')) if FILE.is_file() else {}


def place(name, default=None):
    """The folder or file with this name. A missing one only matters to the script that asks for it."""
    at = _SET.get(name) or default
    if at is None: raise SystemExit(f'The place "{name}" is missing in {FILE}. tools/character-reel/README.md says what it is.')
    return Path(at)


WORK = place('work', REPO / 'kjk-artifacts/character-reel')
TAKES = WORK / 'takes'
STUDIO = place('studio', REPO / 'target/dev/release/kjk-studio.exe')
