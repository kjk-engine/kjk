"""The sound of the reel, made from nothing but numbers: a slow pulse at 100 beats a minute, whooshes at the changes, and the hum of a blade.
music.py OUT.wav SECONDS EVENTS.json      events: [[seconds, "whoosh" | "hit" | "ignite" | "tick"], ...] and sections: {"energy": [[seconds, 0..1], ...]}"""
import json, sys
import numpy as np
from scipy.io import wavfile
from scipy.signal import butter, sosfilt, fftconvolve
R = 44100; rng = np.random.default_rng(4); out, seconds, ev = sys.argv[1], float(sys.argv[2]), json.load(open(sys.argv[3], encoding='utf8'))
N = int(R * seconds); t = np.arange(N) / R; BEAT = .6; L = np.zeros((N, 2))
en = np.interp(t, *zip(*ev['energy']))
def band(x, lo, hi, n=2): return sosfilt(butter(n, [lo, hi], 'band', fs=R, output='sos'), x)
def low(x, hi, n=2): return sosfilt(butter(n, hi, 'low', fs=R, output='sos'), x)
def put(x, at, g=1., pan=0.):
    i = int(at * R)
    if i >= N or i < 0: return
    x = x[:N - i]; L[i:i + len(x), 0] += x * g * np.cos((pan + 1) * np.pi / 4) * 1.41; L[i:i + len(x), 1] += x * g * np.sin((pan + 1) * np.pi / 4) * 1.41
def note(m): return 440 * 2 ** ((m - 69) / 12)
# Four chords in D minor, one for each two bars.
CH = [(38, (50, 57, 62, 65, 69)), (34, (46, 53, 58, 62, 65)), (41, (53, 57, 60, 65, 69)), (36, (48, 55, 60, 64, 67))]
bar = 4 * BEAT
for k in range(int(seconds / (2 * bar)) + 1):
    root, ns = CH[k % 4]; n = int(R * (2 * bar + 1.2)); u = np.arange(n) / R; env = np.minimum(1, u / .8) * np.minimum(1, np.maximum(0, (2 * bar + 1.2 - u) / 1.2)); pad = np.zeros((n, 2))
    for q in ns:
        for det, side in ((-.06, 0), (.05, 1), (.0, 0), (.02, 1)):
            f = note(q + det); s = sum(np.sin(2 * np.pi * f * h * u + rng.random() * 6) / h ** 1.6 for h in range(1, 9)); pad[:, side] += s
    i = int(k * 2 * bar * R); m = min(n, N - i)
    if m > 0: L[i:i + m] += (pad * env[:, None] * .011)[:m] * (.55 + .45 * en[i:i + m, None])
    # A bass in eighths that follows the energy.
    for e in range(16):
        at = k * 2 * bar + e * BEAT / 2; g = np.interp(at, *zip(*ev['energy'])) if at < seconds else 0
        if g < .3: continue
        u = np.arange(int(R * .3)) / R; f = note(root + (12 if e % 8 in (3, 6) else 0)); s = np.tanh(2.2 * low(np.sign(np.sin(2 * np.pi * f * u)) * .6 + np.sin(2 * np.pi * f * u), 420)) * np.exp(-u * 9) * np.minimum(1, u / .004)
        put(s, at, .20 * g)
for b in range(int(seconds / BEAT)):
    at = b * BEAT; g = np.interp(at, *zip(*ev['energy']))
    if g >= .45:
        u = np.arange(int(R * .38)) / R; k = np.sin(2 * np.pi * (46 * u + 62 * (1 - np.exp(-u * 32)) / 32 * 2.1)) * np.exp(-u * 8.5); put(k, at, .55 * g)
    if g >= .6 and b % 2:
        u = np.arange(int(R * .22)) / R; put(band(rng.normal(size=len(u)), 900, 6500) * np.exp(-u * 19), at, .16 * g)
    if g >= .6:
        for h in (0, .5):
            u = np.arange(int(R * .05)) / R; put(band(rng.normal(size=len(u)), 7000, 15000) * np.exp(-u * 75), at + h * BEAT, .07 * g, .3 if h else -.3)
for at, what, *_ in ev['events']:
    if what == 'whoosh':
        n = int(R * .75); u = np.arange(n) / R; x = rng.normal(size=n); env = np.exp(-((u - .38) / .15) ** 2); a, b = band(x, 250, 1400), band(x, 1400, 6000); s = (a * (1 - u / .75) + b * u / .75) * env
        put(s * (1 - u / .75), at - .38, .16, -.7); put(s * u / .75, at - .38, .16, .7)
    if what == 'hit':
        u = np.arange(int(R * 1.8)) / R; put(np.sin(2 * np.pi * (38 * u + 50 * (1 - np.exp(-u * 18)) / 18)) * np.exp(-u * 2.6), at, .62); put(low(rng.normal(size=len(u)), 1800) * np.exp(-u * 7), at, .20)
    if what == 'tick':
        u = np.arange(int(R * .09)) / R; put(band(rng.normal(size=len(u)), 2500, 9000) * np.exp(-u * 60) + .5 * np.sin(2 * np.pi * 1900 * u) * np.exp(-u * 70), at, .10)
    if what == 'ignite':
        long = float(_[0]) if _ else 2.; n = int(R * long); u = np.arange(n) / R; f = 92 + 60 * np.exp(-u * 7); ph = 2 * np.pi * np.cumsum(f) / R; hum = (np.sin(ph) + .6 * np.sin(2.01 * ph) + .35 * np.sin(3 * ph)) * (1 + .18 * np.sin(2 * np.pi * 5.3 * u))
        crack = band(rng.normal(size=n), 900, 5200) * np.exp(-u * 9); env = np.minimum(1, u / .03) * np.minimum(1, (long - u) / .35); put((hum * .11 + crack * .30) * env, at)
# A little room, then a soft limit.
n = int(R * 1.5); ir = rng.normal(size=(n, 2)) * np.exp(-np.arange(n) / R * 4.2)[:, None]; ir /= np.sqrt((ir ** 2).sum(0))
wet = np.stack([fftconvolve(L[:, c], ir[:, c])[:N] for c in (0, 1)], 1); L = L + .16 * wet
fade = np.minimum(1, t / .3) * np.clip((seconds - t) / 1.6, 0, 1); L = np.tanh(L * 1.15 * fade[:, None]) ; L *= .84 / np.abs(L).max()
wavfile.write(out, R, (L * 32767).astype(np.int16)); print(out, seconds)
