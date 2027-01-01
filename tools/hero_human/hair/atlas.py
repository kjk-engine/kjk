"""Paint the flat strand sheet. The RGB channels stay unassociated with coverage."""
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

SIZE = 4096
# Each interval is in texels. The left half is continuous for the inner shells.
BANDS = [(0, 1408), (2048, 2464), (2464, 2880), (2880, 3296),
         (3296, 3552), (3552, 3808), (3808, 3952), (3952, 4096), (1408, 2048)]


def paint(index, width, rng):
    inner = index in (0, 8)
    fine = index >= 6
    count = [1.32, 1.17, 1.04, .94, .64, .48, .16, .085, 1.65][index]
    strands = int(width * count)
    x = rng.random(strands)
    phase = rng.uniform(-np.pi, np.pi, strands)
    seed = rng.random(strands)
    # A few fibres separate from the rest of each lock.
    frizz = rng.random(strands) ** 7
    hue = rng.normal(0, .033, strands)
    tone = np.clip(rng.normal(1, .21, strands) + .094 * np.sin(x * 49 + index)
                   + .075 * np.cos(x * 25 - 1), .48, 1.72)
    root = rng.beta(1.7, 4, strands) * (.075 if inner else .115) + .001
    tip = .998 - rng.random(strands) ** 1.7 * (.19 if index==8 else .028 if inner else .30)
    bend = rng.normal(0, .011 if inner else .024, strands)
    radius = rng.uniform(.58, 1.14, strands) * (1 if inner else 1.13)
    # Four successive exposures keep the foremost fibre distinct at crossings.
    out = np.empty((SIZE, width, 11), np.float32)
    for start in range(0, SIZE, 128):
        v = (np.arange(start, start+128)[:, None] + .5) / SIZE
        s = np.clip((v-root)/(tip-root), 0, 1)
        taper = np.minimum(np.clip(s*50, 0, 1), np.clip((1-s)*14, 0, 1))**.45
        if inner:
            taper = np.minimum(np.clip(s*100, 0, 1), np.clip((1-s)*95, 0, 1))**.4
        spread = (x - .5) * (1 if inner else .68 + .055*np.sin(7*v+index) - .21*v**4)
        pos = .5 + spread + (bend + frizz*(.018 if inner else .065)*np.sin(7*v+phase))*np.sin(3.14*v)
        pos += (.005 if inner else .033)*np.sin(x*22+v*5+index)*np.sin(v*3)
        pos += (.002 if inner else .009)*np.sin(11*v+phase)*(.44+frizz)
        pos += (0 if inner else .056)*np.cos(8*v+index*3)
        pos = pos*width + .56*np.sin(v*75+phase) + 1.13*np.sin(32*v+phase*2)
        if not inner:
            pos = np.clip(pos, 4, width-5)
        lum = tone*(.90+.13*v+.048*np.sin(22*v+phase)+.04*np.sin(5*v+phase*3))
        wave = np.gradient(pos, axis=0)
        row = np.arange(128)[:, None] * width
        area = 128*width
        buf = np.zeros((area, 7), np.float32)
        alpha = np.zeros(area, np.float32)
        for group in range(4):
            moment = np.zeros((area, 7), np.float32)
            weights = np.zeros(area, np.float32)
            sl = slice(group, None, 4)
            for dx in (-1, 0, 1, 2):
                k = np.floor(pos[:, sl]).astype(int) + dx
                px = (row + k % width).ravel()
                delta = k - pos[:, sl]
                a = np.clip(.52 + radius[sl]*taper[:, sl] - abs(delta), 0, 1)
                a *= np.minimum(1, taper[:, sl]*3)
                weights += np.bincount(px, weights=a.ravel(), minlength=area)
                for j, data in enumerate((lum[:, sl], hue[sl], seed[sl], s[:, sl],
                                          delta, wave[:, sl], frizz[sl])):
                    moment[:, j] += np.bincount(px, weights=(a*data).ravel(), minlength=area)
            blend = np.minimum(1, weights)
            buf *= (1-blend[:, None])
            buf += moment/np.maximum(weights[:, None], 1)
            alpha += (1-alpha)*blend
        buf /= np.maximum(alpha[:, None], .0001)
        L, warm, rand, length, edge, tilt, fly = buf.T
        # The nearest painted colour fills the transparent gutters.
        color = np.stack([98*L, (79+59*warm)*L, (66+63*warm)*L], axis=1)
        tx = -.32*edge
        ty = -tx*tilt
        nz = np.sqrt(np.maximum(.001, 1-tx*tx-ty*ty))
        open_hair = [133, 186, 206, 214, 224, 232, 241, 245, 184][index]
        data = np.column_stack((color, 255*alpha, 143+16*(rand-.5), rand*255,
                                open_hair+10*fly, length*255, 127.5*(1+tx),
                                127.5*(1+ty), 127.5*(1+nz)))
        out[start:start+128] = data.reshape(128, width, -1)
    if index == 8:
        y, x = np.ogrid[0:1:complex(SIZE), 0:1:complex(width)]
        variation = np.sin(54*x+3*y)*.024 + .035*np.sin(107*x+5*y)
        fade = np.clip((.91-y+variation)/.24, 0, 1)
        out[:, :, 3] *= fade*np.clip(13*np.minimum(x,1-x),0,1)
    if index == 0:
        y = np.linspace(0,1,SIZE)[:,None]
        out[:, :, 3] *= np.clip(y/.068,0,1)
    gap = out[:, :, 3] < 1
    _, labels = cv2.distanceTransformWithLabels(gap.astype('uint8'), cv2.DIST_L2, 5,
                                                labelType=cv2.DIST_LABEL_PIXEL)
    out[gap] = out[~gap][labels[gap]-1]
    out[gap, 3] = 0
    if not inner:
        out[:, :6, 3] = out[:, -6:, 3] = 0
    return np.clip(out[::-1]+.5, 0, 255).astype('uint8')


def make(folder: Path):
    rng = np.random.default_rng(10805)
    atlas = np.empty((SIZE, SIZE, 11), 'uint8')
    for index, (a, b) in enumerate(BANDS):
        atlas[:, a:b] = paint(index, b-a, rng)
    for name, channels in [('hair', slice(4)), ('hair_rm', slice(4, 8)), ('hair_n', slice(8, 11))]:
        Image.fromarray(atlas[:, :, channels]).save(folder / (name+'.png'), compress_level=3)


if __name__ == '__main__':
    import sys

    make(Path(sys.argv[1]))
