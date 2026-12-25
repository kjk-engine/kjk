"""Lets 12 jobs ask for places at the same time and makes sure that the limit is never broken.

    python test_places.py
"""

import random
import sys
import tempfile
import threading
import time
from pathlib import Path

from places import LOST, attempt, busy, give, opened, take

CAP = 6


def main() -> int:
    good, wrong, done = 0, [], []
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        path = Path(folder) / "state.db"
        data = opened(path)
        data.execute("update place_cap set cap = ?", (CAP,))

        def work(i: int):
            mine, chance = opened(path), random.Random(i)
            for _ in range(2):
                if not take(mine, f"job {i}", chance.choice((1, 2, 3)), 60, 0.01):
                    wrong.append(f"job {i} got no places")
                if busy(mine) > CAP:
                    wrong.append("too many places are taken")
                time.sleep(0.01)
                give(mine, f"job {i}")
            done.append(i)
            mine.close()

        threads = [threading.Thread(target=work, args=(i,)) for i in range(12)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
        good += not wrong and len(done) == 12 and busy(data) == 0
        # Whoever takes places again has only the new ones.
        take(data, "a", 2, 1, 0.01)
        take(data, "a", 3, 1, 0.01)
        good += busy(data) == 3
        # A job that wants many places is not overtaken by one that wants a single place.
        take(data, "a", 5, 1, 0.01)
        now = time.time()
        big, small = (data.execute("insert into queue (job, count, seen) values (?, ?, ?)", (j, n, now)).lastrowid for j, n in (("b", 3), ("c", 1)))
        good += not attempt(data, big, "b", 3, now) and not attempt(data, small, "c", 1, now)
        give(data, "a")
        good += attempt(data, big, "b", 3, now) and attempt(data, small, "c", 1, now)
        # Nobody gave these places back.
        later = now + LOST + 1
        last = data.execute("insert into queue (job, count, seen) values ('d', 6, ?)", (later,)).lastrowid
        good += attempt(data, last, "d", 6, later)
        data.close()
    for what in set(wrong):
        print(what)
    print(good, "of 5 tests passed")
    return good < 5


if __name__ == "__main__":
    sys.exit(main())
