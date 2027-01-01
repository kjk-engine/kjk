"""Runs several jobs of the reel beside each other.

run.py film women men bastila body_f body_m        films these shots, each in a Studio of its own
run.py edit "faces" "bodies wardrobe" "speech"     renders sections of the edit, one lane for each text
run.py parts walk robes masks weapons hilt finale  films the shots of the equipment reel

`queue` in places.json is the start of a command line that waits for room on the computer. {gb} and {ram} stand for
the video memory and the memory of a job in GB."""
import os, subprocess, sys
from places import HERE, WORK, _SET

NEED = {'film': (3, 3), 'parts': (3, 3), 'edit': (0, 2)}


def main(what, jobs):
    gb, ram = NEED[what]; logs = WORK / 'logs'; logs.mkdir(parents=True, exist_ok=True); running = []
    queue = [str(x).format(gb=gb, ram=ram) for x in _SET.get('queue', [])]
    for i, job in enumerate(jobs):
        log = logs / f'{what}_{i}.txt'; words = (['part'] if what == 'edit' else []) + job.split()
        with open(log, 'w', encoding='utf8') as f:
            running.append((job, log, subprocess.Popen([*queue, sys.executable, str(HERE / f'{what}.py'), *words], stdout=f, stderr=subprocess.STDOUT, env=dict(os.environ, PYTHONUTF8='1'))))
    bad = 0
    for job, log, p in running:
        code = p.wait(); bad += code != 0; print(f'== {job}: exit {code}'); print('\n'.join(log.read_text(encoding='utf8', errors='replace').splitlines()[-8:]), flush=True)
    return bad


if __name__ == '__main__':
    if len(sys.argv) < 3 or sys.argv[1] not in NEED: sys.exit(__doc__)
    sys.exit(main(sys.argv[1], sys.argv[2:]))
