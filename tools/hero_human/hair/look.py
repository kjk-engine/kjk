"""Quick pictures of a hairstyle on the plain base head, without the game and without Blender. They take a few seconds, so use them after every change.

    python look.py OUT.png STYLE_FOLDER...

Each style gets one row with six views. The light is simple, so the pictures show shape, gaps, clipping and the flow of the hair. Only the game shows the final look.
"""
import json
import sys
from pathlib import Path

import cv2
import numpy as np
import torch

import check

VIEWS = [('front', 0, 6), ('half', 38, 6), ('side', 90, 4), ('behind', 142, 4), ('back', 180, 4), ('from above', 205, 48)]  # degrees around the head and above it
SIZE, PIXEL = 520, .62  # pixels across, and millimetres
LABEL = 44  # the height of the strip above a row
SKIN, EYES, GOLD = (.80, .60, .50), (.55, .55, .55), (.85, .68, .30)


def samples(v, f, step, dev):
    """Places spread evenly over the triangles: which triangle, and the shares of its corners."""
    t = v[f]
    area = .5*torch.linalg.norm(torch.linalg.cross(t[:, 1]-t[:, 0], t[:, 2]-t[:, 0]), dim=1)
    i = torch.repeat_interleave(torch.arange(len(f), device=dev), torch.clamp(torch.ceil(area/step), 3).long())
    r = torch.rand(len(i), 2, device=dev)
    r = torch.where((r.sum(1) > 1)[:, None], 1-r, r)
    return i, torch.stack([1-r.sum(1), r[:, 0], r[:, 1]], 1)


def row(style, dev):
    """The six views of one style in one picture."""
    parts, _ = check.fitted(style)
    torch.manual_seed(0)
    pic = torch.tensor(cv2.cvtColor(cv2.imread(str(style/'hair.png'), cv2.IMREAD_UNCHANGED), cv2.COLOR_BGRA2RGBA), device=dev)
    paint = torch.tensor(cv2.imread(str(style/'scalp_hair.png'), cv2.IMREAD_GRAYSCALE), device=dev)
    at = lambda im, uv: im[(uv[:, 1]*len(im)).long() % len(im), (uv[:, 0]*len(im)).long() % len(im)]/255.  # noqa: E731
    P, N, C = [], [], []
    for name, p in parts.items():
        v, uv = (torch.tensor(p[k], device=dev, dtype=torch.float32) for k in ('v', 'uv'))
        f = torch.tensor(p['f'], device=dev, dtype=torch.long)
        n = torch.linalg.cross(v[f[:, 1]]-v[f[:, 0]], v[f[:, 2]]-v[f[:, 0]])
        i, w = samples(v, f, .09, dev)
        q = (v[f[i]]*w[..., None]).sum(1)
        u = (uv[f[i]]*w[..., None]).sum(1)
        if name == 'hd_face':
            c = torch.tensor(SKIN, device=dev)*(1-.75*at(paint, u))[:, None]
        elif name == 'hd_eyes' or 'gold' in name or 'metal' in name:
            c = torch.tensor(EYES if name == 'hd_eyes' else GOLD, device=dev).expand(len(q), 3)
        else:
            if name == 'hd_loose':
                u = u*torch.tensor([.2, 1.], device=dev)+torch.tensor([.8, 0.], device=dev)
            c = at(pic, u)
            ok = c[:, 3] > .43
            q, i, c = q[ok], i[ok], c[ok, :3]
        P.append(q)
        N.append(torch.nn.functional.normalize(n[i], dim=1))
        C.append(c)
    P, N, C = torch.cat(P), torch.cat(N), torch.cat(C)
    face = parts['hd_face']['v']
    middle = torch.tensor([0, face[:, 1].max()-125, face[:, 2].mean()], device=dev, dtype=torch.float32)
    out = []
    for _, around, high in VIEWS:
        a, h = np.radians(around), np.radians(high)
        d = np.array([np.sin(a)*np.cos(h), np.sin(h), -np.cos(a)*np.cos(h)])  # The head looks along -z.
        right = np.cross([0, 1, 0], d)
        right /= np.linalg.norm(right)
        m = torch.tensor(np.stack([right, np.cross(d, right), d]), device=dev, dtype=torch.float32)
        s = (P-middle)@m.T
        x, y = (s[:, 0]/PIXEL+SIZE/2).long(), (SIZE/2-s[:, 1]/PIXEL).long()
        ok = (x >= 0) & (x < SIZE) & (y >= 0) & (y < SIZE)
        ids = torch.nonzero(ok)[:, 0]
        cell = y[ids]*SIZE+x[ids]
        front = torch.full((SIZE*SIZE,), -1, device=dev, dtype=torch.long)
        near = torch.full((SIZE*SIZE,), -1e9, device=dev).scatter_reduce_(0, cell, s[ids, 2], 'amax')
        top = s[ids, 2] >= near[cell]
        front[cell[top]] = ids[top]
        light = torch.nn.functional.normalize(m[2]*.7+m[1]*.6+m[0]*.35, dim=0)
        k = front.clamp(0)
        n = N[k]
        n = n*torch.sign((n@m[2])[:, None]+1e-9)
        c = C[k]*(.45+.95*(n@light).clamp(0))[:, None]
        c[front < 0] = .22
        out.append((c.clamp(0, 1)**.8*255).reshape(SIZE, SIZE, 3).cpu().numpy().astype(np.uint8))
    # The label has a strip of its own, so that it hides no hair.
    im = np.ascontiguousarray(np.vstack([np.full((LABEL, SIZE*len(VIEWS), 3), 28, np.uint8), np.hstack(out)]))
    meta = json.loads((style/'hair.json').read_text(encoding='utf8'))
    cv2.putText(im, f"{style.name}, {meta['triangles']} triangles", (12, 31), cv2.FONT_HERSHEY_SIMPLEX, .8, (255, 255, 255), 2, cv2.LINE_AA)
    return im


def main(out, *styles):
    dev = 'cuda' if torch.cuda.is_available() else 'cpu'
    rows = [row(Path(s), dev) for s in styles]
    cv2.imwrite(str(out), cv2.cvtColor(np.vstack(rows), cv2.COLOR_RGB2BGR))


if __name__ == '__main__':
    main(*sys.argv[1:])
