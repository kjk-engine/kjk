"""Lets one program at a time read, change and write a file that all garments share. Without it, a row gets lost when two garments write their
rows at the same moment. The file has no other imports, because `far.py` also runs without the packages of the tools."""
import contextlib
import hashlib
import os
import tempfile
import time
from pathlib import Path


def taken(f) -> bool:
    """Tries to hold an open file, and tells whether another program has it."""
    try:
        f.seek(0)
        if os.name == "nt":
            import msvcrt

            msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl

            fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return False
    except OSError:
        return True


@contextlib.contextmanager
def one_of(places: int, name: str):
    """Waits for one of a few places that all programs on the computer share. The locks lie in the folder for temporary files, so they never
    get into a mod. A place becomes free when its program ends."""
    files = [open(Path(tempfile.gettempdir()) / f"kjk-equipment-{name}{f'-{k}' if k else ''}.lock", "a+") for k in range(places)]
    try:
        while all(taken(f) for f in files):
            time.sleep(0.2)
        yield
    finally:
        for f in files:
            f.close()


def only_one(path: Path):
    """Waits until no other program holds this file."""
    return one_of(1, hashlib.sha1(str(Path(path).resolve()).lower().encode()).hexdigest()[:16])
