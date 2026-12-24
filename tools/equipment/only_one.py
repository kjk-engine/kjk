"""Lets one program at a time read, change and write a file that all garments share. Without it, a row gets lost when two garments write their
rows at the same moment. The file has no other imports, because `far.py` also runs without the packages of the tools."""
import contextlib
import hashlib
import os
import tempfile
import time
from pathlib import Path


@contextlib.contextmanager
def only_one(path: Path):
    """Waits until no other program holds this file. The lock lies in the folder for temporary files, so it never gets into a mod. It ends with
    the program."""
    name = hashlib.sha1(str(Path(path).resolve()).lower().encode()).hexdigest()[:16]
    with open(Path(tempfile.gettempdir()) / f"kjk-equipment-{name}.lock", "a+") as f:
        while True:
            try:
                f.seek(0)
                if os.name == "nt":
                    import msvcrt

                    msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
                else:
                    import fcntl

                    fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
                break
            except OSError:
                time.sleep(0.2)
        yield
