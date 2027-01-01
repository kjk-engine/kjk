"""kjk Studio without a window, for the films of the reel."""
import json, os, shutil, subprocess, time, uuid
from pathlib import Path
from places import HERE, REPO, STUDIO, WORK
BOX = WORK / 'studio'


class Studio:
    def __init__(self, mod, row=4, size='1920x1080', game='k1', rig=None):
        self.tag = 'r' + uuid.uuid4().hex[:8]; self.size = size; self.home = BOX / f'_{self.tag}'; self.home.mkdir(parents=True)
        self.L = self.home / 'studio' / f'editor-link-{self.tag}'; self.n = 0; self.k = 0
        env = dict(os.environ, KJK_HOME=str(self.home), KJK_EDITOR_LINK=self.tag, KJK_MUTE='1', KJK_NO_SPLASH='1', CARGO_MANIFEST_DIR=str(REPO / 'crates/ui'))
        self.log = open(self.home / 'log.txt', 'w')
        self.p = subprocess.Popen([str(STUDIO), 'character', game, *(['--mod', str(Path(mod).resolve())] if mod else []), '--appearance', str(row), '--clip', 'pause1',
            '--lighting', 'enhanced', '--headless', '--size', size, '--cmds', 'edit ui link on; wait 7000s'], env=env, cwd=self.home, stdout=self.log, stderr=self.log)
        self.until(self.live, 300, 'Studio did not start')
        shutil.copy(HERE / 'lights.json', self.L / 'lights.json'); self.cmd(f'light_set load {(self.L / "lights.json").as_posix()}')

    def live(self):
        try: return json.loads((self.L / 'live.json').read_text(encoding='utf8'))
        except (OSError, ValueError): return {}

    def until(self, done, seconds, what):
        end = time.time() + seconds
        while not (r := done()):
            assert self.p.poll() is None, f'Studio closed; see {self.home}/log.txt'
            if time.time() > end: raise TimeoutError(what)
            time.sleep(0.01)
        return r

    def cmd(self, c, quiet=False):
        self.n += 1; t = self.L / 'inbox.tmp'; t.write_text(c + '\n', encoding='utf8'); os.replace(t, self.L / 'inbox.txt'); n = self.n
        def answered():
            d = self.live(); busy = (d.get('character') or (d.get('untrusted_metadata') or {}).get('character') or {}).get('busy')
            return d if d.get('answered', 0) >= n and not busy else None
        r = self.until(answered, 240, c)['answers'][-1]; r = str(r.get('answer', (r.get('untrusted_metadata') or {}).get('answer')))
        if not r.startswith('ok') and not quiet: print('NOT OK:', c[:110], '->', r[:300], flush=True)
        return r

    def calm(self, still=6, most=150):
        """Waits until no shader is compiled any more."""
        def count():
            t = (self.home / 'log.txt').read_text(encoding='utf8', errors='replace'); return t.count('pipeline'), t.count('compiled'), t.count('were ready')
        end = time.time() + most; old, same = None, time.time()
        while time.time() < end and time.time() - same < still:
            self.picture(None); k = count()
            if k != old: old, same = k, time.time()
            time.sleep(0.7)

    def picture(self, out, size=None):
        f = self.L / f'pic{self.k}.png'; self.k += 1; self.cmd(f'shot view {f.name} {size or self.size}')
        def whole():
            try: return f.read_bytes()[-8:-4] == b'IEND'
            except OSError: return False
        self.until(whole, 240, f.name)
        if out: Path(out).parent.mkdir(parents=True, exist_ok=True); shutil.copy(f, out)
        f.unlink(missing_ok=True)

    def film(self, out, seconds, commands, fps=30, draws=2, lead=24):
        k = self.k; self.k += 1; out = Path(out); out.parent.mkdir(parents=True, exist_ok=True)
        (self.L / f'job{k}.json').write_text(json.dumps(dict(out=f'film{k}.mp4', fps=fps, draws=draws, lead=lead, seconds=seconds, commands=[list(c) for c in commands])), encoding='utf8')
        self.cmd(f'film job{k}.json'); f, e = self.L / f'film{k}.mp4', self.L / f'film{k}.error.txt'
        def done():
            if e.exists(): raise RuntimeError(e.read_text())
            return f.exists()
        self.until(done, 120 + seconds * fps * 3, out.name); time.sleep(0.05); shutil.move(f, out)
        return out

    def close(self):
        self.p.terminate(); self.p.wait(120); self.log.close(); shutil.rmtree(self.home, ignore_errors=True)
    def __enter__(self): return self
    def __exit__(self, *a):
        if a[0]: self.p.terminate(); self.p.wait(120); self.log.close(); print('Studio log:', self.home / 'log.txt', flush=True)
        else: self.close()
