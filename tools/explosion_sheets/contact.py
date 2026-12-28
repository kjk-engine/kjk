"""Shows a sheet's frames over a dark room, to judge a simulation before the game has it."""
import sys
import numpy as np
from PIL import Image

path, out = sys.argv[1], sys.argv[2]
picks = [int(x) for x in sys.argv[3].split(",")] if len(sys.argv) > 3 else list(range(0, 64, 4))
ambient = float(sys.argv[4]) if len(sys.argv) > 4 else 0.5
albedo = np.array([float(x) for x in sys.argv[5].split(",")]) if len(sys.argv) > 5 else np.array([0.3, 0.28, 0.26])
d = np.load(path)
fire, smoke, front = (d[k].astype(np.float32)[picks] for k in ("fire", "smoke", "front"))
lit = 0.15 * smoke[..., 0] + 0.45 * smoke[..., 1] + 0.75 * smoke[..., 2] + 0.35 * front
rgb = 0.05 * (1 - smoke[..., 3:]) + lit[..., None] * albedo * ambient + fire
rgb = rgb * (2.51 * rgb + 0.03) / (rgb * (2.43 * rgb + 0.59) + 0.14)
rgb = (np.clip(rgb, 0, 1) ** (1 / 2.2) * 255).astype(np.uint8)
cols = 6
rows = -(-len(picks) // cols)
s = rgb.shape[1]
sheet = np.zeros((rows * s, cols * s, 3), np.uint8)
for i, f in enumerate(rgb):
    y, x = divmod(i, cols)
    sheet[y * s:(y + 1) * s, x * s:(x + 1) * s] = f
Image.fromarray(sheet).save(out)
