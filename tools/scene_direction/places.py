"""Shares the places for working agents between the scene leaders, so that never too many work at the same time.

    python places.py state.db take JOB 3     gives back what this job has, and waits until it can have 3 places
    python places.py state.db give JOB       gives back all places of this job
    python places.py state.db cap 12         changes how many agents may work at once
    python places.py state.db list           shows who works and who waits

Whoever asks first gets the places first. `take` gives up after 8 minutes with the code 3, and then the same command
can be started again. The places of a job that nobody gave back are free again after 40 minutes.
"""

import argparse
import sqlite3
import sys
import time
from pathlib import Path

CAP = 16
LOST = 40 * 60  # seconds after which a job has surely forgotten its places
GONE = 30  # seconds without a sign after which nobody waits any more


def opened(path: Path) -> sqlite3.Connection:
    data = sqlite3.connect(path, timeout=60, isolation_level=None)
    data.execute("pragma journal_mode = wal")
    data.execute("pragma synchronous = normal")
    data.execute("create table if not exists places (job text, count integer, taken real)")
    data.execute("create table if not exists queue (number integer primary key autoincrement, job text, count integer, seen real)")
    data.execute("create table if not exists place_cap (one integer primary key check (one = 1), cap integer)")
    data.execute("insert or ignore into place_cap values (1, ?)", (CAP,))
    return data


def cap(data: sqlite3.Connection) -> int:
    return data.execute("select cap from place_cap").fetchone()[0]


def busy(data: sqlite3.Connection) -> int:
    return data.execute("select coalesce(sum(count), 0) from places").fetchone()[0]


def attempt(data: sqlite3.Connection, number: int, job: str, count: int, now: float) -> bool:
    """Takes the places when they are free and nobody else has waited longer."""
    data.execute("begin immediate")
    try:
        data.execute("delete from places where taken < ?", (now - LOST,))
        data.execute("update queue set seen = ? where number = ?", (now, number))
        data.execute("delete from queue where seen < ?", (now - GONE,))
        first = data.execute("select min(number) from queue").fetchone()[0]
        good = first == number and busy(data) + count <= cap(data)
        if good:
            data.execute("insert into places values (?, ?, ?)", (job, count, now))
            data.execute("delete from queue where number = ?", (number,))
        data.execute("commit")
        return good
    except BaseException:
        data.execute("rollback")
        raise


def take(data: sqlite3.Connection, job: str, count: int, patience: float, pause: float = 2.0) -> bool:
    if count > cap(data):
        raise SystemExit(f"there are only {cap(data)} places")
    begin = time.time()
    give(data, job)  # nobody may hold places while waiting for more, because then all could wait for each other
    number = data.execute("insert into queue (job, count, seen) values (?, ?, ?)", (job, count, begin)).lastrowid
    while not attempt(data, number, job, count, time.time()):
        if time.time() - begin > patience:
            data.execute("delete from queue where number = ?", (number,))
            return False
        time.sleep(pause)
    return True


def give(data: sqlite3.Connection, job: str) -> int:
    return data.execute("delete from places where job = ?", (job,)).rowcount


def main() -> int:
    ask = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ask.add_argument("state", type=Path)
    ask.add_argument("what", choices=("take", "give", "cap", "list"))
    ask.add_argument("rest", nargs="*")
    ask.add_argument("--patience", type=float, default=480)
    given = ask.parse_args()
    data, rest = opened(given.state), given.rest
    if given.what == "take":
        begin = time.time()
        if not take(data, rest[0], int(rest[1]), given.patience):
            print("no places yet, start the same command again")
            return 3
        print(f"{rest[0]} has {rest[1]} places after {time.time() - begin:.0f} s")
    elif given.what == "give":
        give(data, rest[0])
        print(f"{busy(data)} of {cap(data)} places are taken")
    elif given.what == "cap":
        data.execute("update place_cap set cap = ?", (int(rest[0]),))
        print(cap(data), "places")
    else:
        print(f"{busy(data)} of {cap(data)} places are taken")
        for job, count, taken in data.execute("select * from places order by taken"):
            print(f"{job}: {count} for {(time.time() - taken) / 60:.0f} min")
        for number, job, count, _ in data.execute("select * from queue where seen > ? order by number", (time.time() - GONE,)):
            print(f"{job} waits for {count}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
