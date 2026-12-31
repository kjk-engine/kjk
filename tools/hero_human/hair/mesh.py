"""Cut, subdivide and fit existing MakeHuman OBJ meshes. Work in millimetres."""
from collections import Counter
import json
import os
from pathlib import Path
import sys

import cv2
import networkx as nx
import numpy as np
from scipy.spatial import cKDTree
from scipy.ndimage import map_coordinates

from atlas import BANDS, SIZE

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c

# A trial writes into a folder of its own, so that nobody else's build sees half a style.
ROOT = Path(os.environ.get('HAIR_ROOT', c.HERO / 'hair'))
SOURCE = Path(os.environ.get('HAIR_SOURCE', c.WORK / 'mpfb_user_data/hair'))
COUNT = None  # the most triangles of a style whose recipe names no number
AUTHORS = ['Data Collection AB', 'Joel Palmius', 'Jonas Hauquier']


def unit(a):
    return a / np.maximum(1e-10, np.linalg.norm(a, axis=-1, keepdims=True))


def sat(t):
    return np.clip(t, 0, 1)


def project(x, p):
    return np.sum(x*p, axis=-1)


def load_head(name, gender, refresh):
    folder = ROOT / '_fit' / name
    folder.mkdir(exist_ok=True, parents=True)
    if refresh or not (folder / 'body.npz').exists():
        import build_head
        import character

        spec = c.HERO / 'characters' / (name + '.json')
        if spec.exists():
            h = character.head(json.loads(spec.read_text(encoding='utf8')), spec.parent)
        else:
            h = build_head.Head(gender)
        for part in h.parts.build(h.full, h.eyes, h.scale, h.ring, h.ring_n, h.prefix):
            np.savez(folder / (part.name+'.npz'), v=part.v, f=part.f, uv=part.uv, n=part.n)
        b = h.join.body
        np.savez(folder / 'body.npz', v=b['v'], f=b['f'][~b['head_faces']], eyes=h.eyes)
    return folder


class Obj:
    def __init__(self, name):
        folder = SOURCE / name
        header = next(folder.glob('*.mhclo')).read_text(encoding='utf8').split('uuid')[0]
        if 'explicitly released as CC0' not in header or not all(k in header for k in AUTHORS):
            raise ValueError(f'Check the licence of {name}.')
        self.source = dict(name=name, author=AUTHORS, licence='CC0 1.0',
                           url='https://creativecommons.org/publicdomain/zero/1.0/')
        obj = next(folder.glob('*.obj')).read_text(encoding='utf-8-sig').splitlines()
        self.v = np.array([list(map(float, s.split()[1:4])) for s in obj if s.startswith('v ')])*100
        self.tex = np.array([list(map(float, s.split()[1:3])) for s in obj if s.startswith('vt ')])
        faces = [[[int(k)-1 for k in i.split('/')[:2]] for i in s.split()[1:]]
                 for s in obj if s.startswith('f ')]
        self.f, self.t = np.array(faces, dtype=np.int32).transpose(2, 0, 1)
        self.graph = nx.Graph()
        for face in self.f:
            nx.add_cycle(self.graph, face.tolist())
        self.parts = sorted([sorted(i) for i in nx.connected_components(self.graph)], key=len, reverse=True)

    def cut(self, part):
        keep = np.isin(self.f[:, 0], self.parts[part])
        return self.f[keep], self.t[keep]

    def rows(self, part, first_id):
        """Trace the quad rows of the pulled hair from the tie out to the hairline."""
        faces, _ = self.cut(part)
        edges = Counter(tuple(sorted(pair)) for face in faces for pair in zip(face, np.roll(face, 1)))
        boundary = nx.Graph([e for e, n in edges.items() if n == 1])
        ring = next(ids for ids in nx.cycle_basis(boundary) if first_id in ids)
        ring = ring[ring.index(first_id):] + ring[:ring.index(first_id)]
        if self.v[ring[1], 0] < 0:
            ring = ring[:1] + ring[:0:-1]
        rows = {}
        for j, k in enumerate(ring):
            row = [k]
            curr = next(iter(set(self.graph[k])-set(ring)))
            while True:
                row.append(curr)
                if curr in boundary:
                    break
                adj = faces[(faces == curr).any(1) & (faces == row[-2]).any(1)]
                curr, = set(self.graph[curr])-set(adj.flatten())
            rows[j if j <= len(ring)//2 else j-len(ring)] = row[::-1]
        return rows

    def strip(self, part, axis=1):
        """Order a rectangular piece by its corner distances."""
        g = self.graph.subgraph(self.parts[part])
        corners = [k for k in g if g.degree[k] == 2]
        start = max(corners, key=lambda k: self.v[k, axis])
        d0 = nx.single_source_shortest_path_length(g, start)
        other = min(set(corners)-{start}, key=d0.get)
        d1 = nx.single_source_shortest_path_length(g, other)
        ids = np.zeros((d0[other]+1, max(d0.values())-d0[other]+1), int)
        for k, dist in d0.items():
            col = (dist-d1[k]+d0[other])//2
            ids[col, dist-col] = k
        return ids

    def patch(self, ids, across=1, along=1):
        """Subdivide a rectangular cut. Reject faces absent from the source."""
        ids = np.asarray(ids)
        if not hasattr(self, 'quads'):
            self.quads = {tuple(sorted(face)) for face in self.f}
        base = quads(ids)
        assert all(tuple(sorted(face)) in self.quads for face in base)
        nx0, ny0 = ids.shape
        shape = ((nx0-1)*across+1, (ny0-1)*along+1)
        grid = np.indices(shape, dtype=float)
        grid[0] /= across
        grid[1] /= along
        p = sample(self.v[ids], grid)
        return p, grid, tris(quads(np.arange(np.prod(shape)).reshape(shape)))


def sample(p, grid):
    return np.stack([map_coordinates(c0, grid, order=3, mode='nearest')
                     for c0 in np.moveaxis(p, -1, 0)], -1)


def subdivide(p, uv, faces):
    # Split each existing quad at its edge midpoints and centre.
    edges = np.stack([faces,np.roll(faces,-1,axis=1)],-1).reshape(-1,2)
    pairs, order = np.unique(np.sort(edges,axis=1),axis=0,return_inverse=True)
    mid = order.reshape(-1,4)+len(p)
    center = np.arange(len(faces))+len(p)+len(pairs)
    quads = np.stack([faces,mid,np.broadcast_to(center[:,None],faces.shape),np.roll(mid,1,axis=1)],2)
    def split(src):
        return np.concatenate([src,src[pairs].mean(1),src[faces].mean(1)])
    return split(p),split(uv),quads.reshape(-1,4)


def quads(ids):
    return np.stack([ids[:-1, :-1], ids[1:, :-1], ids[1:, 1:], ids[:-1, 1:]], -1).reshape(-1, 4)


def tris(q):
    return q[:, [[0, 1, 2], [0, 2, 3]]].reshape(-1, 3)


def sheet(u, t, band):
    a, b = BANDS[band]
    # The first and last texels of a card are transparent.
    return np.stack([(a+1+sat(u)*(b-a-2))/SIZE, .0005+.999*sat(t)], -1)


class Surface(c.Surface):
    """The same search as in `common`, with at most six threads. Starting threads for a few points costs more than the search."""

    def __init__(self, v, f):
        super().__init__(v, f)
        find = self.tree.query

        class Tree:
            @staticmethod
            def query(p, k, workers):
                return find(p, k=k, workers=1 if len(p) < 3000 else 6)
        self.tree = Tree


# Hair that the game moves. It makes one strand of all the cards of a ponytail, and a strand of its own of each lock that hangs in front of it.
TAIL, LOCK = 1, 2


class Hair:
    def __init__(self, name, gender, base, origin):
        self.name, self.gender = name, gender
        self.origin = np.array(origin, float)
        self.items = []
        self.tress = 0  # What the added cards belong to: 0 for hair on the head, `TAIL` or `LOCK`.
        self.care = 1.  # How much the added cards count when `fewer` takes some of them out.
        self.face = dict(np.load(base/'hd_face.npz'))
        self.face['v'] = self.face['v']*1000-self.origin
        self.skin = Surface(self.face['v'], self.face['f'])
        body = np.load(base/'body.npz')
        v = body['v']*1000-self.origin
        f = body['f']
        self.body = Surface(v, f[(v[f, 1].max(1)>-460) & (abs(v[f, 0]).min(1)<300)])
        self.eyes = body['eyes']*1000-self.origin

    def closest(self, v, body=False):
        target = self.body if body else self.skin
        q, i, w = target.closest(v.reshape(-1, 3))
        if body:
            a, b, d = target.v[target.f[i]].transpose(1, 0, 2)
            n = unit(np.cross(b-a, d-a))
        else:
            n = unit((self.face['n'][target.f[i]]*w[..., None]).sum(1))
        delta = v.reshape(-1, 3)-q
        dist = np.linalg.norm(delta, axis=1)*np.sign(project(n, delta))
        return dist.reshape(v.shape[:-1]), q.reshape(v.shape), n.reshape(v.shape)

    def add(self, v, f, uv, n, depth, strand, swing=0., part=0):
        v, n = v.reshape(-1, 3), unit(n.reshape(-1, 3))
        a, b, d = v[f].transpose(1, 0, 2)
        f = f.copy()
        if np.sum(project(np.cross(b-a, d-a), n[f].mean(1))) < 0:
            f = f[:, ::-1]
        vals = dict(v=v, uv=uv.reshape(-1, 2), n=n, part=np.full(len(f), part, np.uint8), f=f)
        for name, value in [('depth', depth), ('strand', strand), ('swing', swing)]:
            vals[name] = sat(np.broadcast_to(np.asarray(value).ravel(), len(v)))
        vals['tress'] = np.full(len(v), self.tress, np.uint8)
        vals['care'] = self.care
        vals['grid'] = None  # The rows and places of a strip (`layers.add`).
        self.items.append(vals)

    def combine(self):
        items = []
        start = 0
        for item in self.items:
            items.append(dict(item, f=item['f']+start, tress=item.get('tress', np.zeros(len(item['v']), np.uint8))))
            start += len(item['v'])
        return {key: np.concatenate([a[key] for a in items]) for key in items[0] if key not in ('care', 'grid', 'cards')}

    def depth(self, v, body=False):
        """Like `closest`, but right at the neck, where the head and the body are open.

        A place past an open edge has the edge as its nearest place. It is not inside the skin, so its distance is positive.
        """
        dist, q, n = self.closest(v, body)
        if not hasattr(self, 'open_edges'):
            self.open_edges = {}
        if body not in self.open_edges:
            mesh = self.body if body else self.skin
            _, name = np.unique(np.round(mesh.v, 3), axis=0, return_inverse=True)  # The seams of the UVs are no open edges.
            name = name.ravel()
            pairs = np.concatenate([mesh.f[:, [0,1]], mesh.f[:, [1,2]], mesh.f[:, [2,0]]])
            same = np.sort(name[pairs], axis=1)
            _, first, count = np.unique(same, axis=0, return_index=True, return_counts=True)
            ends = mesh.v[pairs[first[count == 1]]]
            ends = ends[(ends[:, :, 1] > -140).all(1) & (ends[:, :, 1] < -60).all(1)] if body else ends[(ends[:, :, 1] < -90).all(1)]
            k = np.linspace(0, 1, 13)[:, None, None]
            self.open_edges[body] = cKDTree((ends[None, :, 0]*(1-k)+ends[None, :, 1]*k).reshape(-1, 3))
        low = dist < 0
        if low.any():
            past = self.open_edges[body].query(q[low], workers=4)[0] < 1.2
            dist[low] = np.where(past, -dist[low], dist[low])
        return dist, q, n

    def clear(self, mesh):
        v = mesh['v']
        thin = np.zeros(len(v), bool)
        thin[mesh['f'][mesh['part'] == 1]] = True
        for body in (False, True):
            cut = v[:, 1] < -95 if body else v[:, 1] > -170
            if not cut.any():
                continue
            for _ in range(3):
                d, q, n = self.depth(v[cut], body)
                # The fine hairs of the hairline lie on the skin.
                margin = np.where(thin[cut], .16, np.where(v[cut,1] < -45, 1.28, .65))
                moving = d < margin
                if not moving.any():
                    break
                v[np.flatnonzero(cut)[moving]] = q[moving]+n[moving]*(margin[moving,None]*1.05)
            print('Body' if body else 'Head', 'minimum distance in mm', d.min().round(3))
            if d.min() < -1e-4:
                raise ValueError('The hair enters the skin.')
        print('Eye centre distances in mm', np.linalg.norm(v[:, None]-self.eyes, axis=2).min(0))

    def clear_faces(self, mesh):
        # A long edge after reduction can cut across a curved temple, an ear or the back.
        v = mesh['v'].astype(float)*1000-self.origin
        f = mesh['f']
        for body in (False, True):
            here = v[f,1].min(1) < -95 if body else v[f,1].max(1) > -165
            mask = here
            for _ in range(20):
                tri = f[mask]
                if not len(tri):
                    break
                a,b,d = v[tri].transpose(1,0,2)
                tests = np.concatenate([(a+b+d)/3,(a+b)/2,(b+d)/2,(d+a)/2,a,b,d])
                signed = np.concatenate([self.depth(p,body)[0] for p in np.array_split(tests, 1+len(tests)//8000)])
                depth = signed.reshape(7,-1).min(0)
                if depth.min() >= .025:
                    break
                amount = np.zeros(len(v))
                np.maximum.at(amount, tri, (.16-depth[:,None])*(depth[:,None]<.025))
                ids = np.where(amount>0)[0]
                normals = self.closest(v[ids],body)[2]
                if not body:
                    # The rim of an ear faces forwards and backwards. There the points move away from the head, or they would go back and forth.
                    ear = (abs(v[ids,0])>76) & (abs(v[ids,1]+20)<45)
                    normals[ear] = unit(normals[ear]*.5+np.sign(v[ids[ear],:1])*[1.,0,0])
                v[ids] += normals*amount[ids,None]
                mask = here & np.isin(f,ids).any(1)
        mesh['v'] = ((v+self.origin)*.001).astype(np.float32)

    def fewer(self, mesh, count):
        """The same look with at most `count` triangles. It needs the style's picture `hair.png`."""
        import fewer

        alpha = cv2.imread(str(ROOT/self.name/'hair.png'), cv2.IMREAD_UNCHANGED)[..., 3]
        alpha = cv2.resize(alpha, (2048, 2048), interpolation=cv2.INTER_AREA)
        # One item can hold many equal cards, and each of them counts as a strip.
        many = [i.get('cards', 1) for i in self.items]
        size = np.repeat([len(i['v'])//k for i, k in zip(self.items, many)], many)
        return fewer.fewer(mesh, size, self.origin, alpha, (self.face['v'], self.face['f']), count,
                           weight=np.repeat([i.get('care', 1.) for i in self.items], many))[0]

    def export(self, sources, label, head, changes, lower=None, count=None):
        """Writes the style. With `count` it has at most that many triangles, and `hair_full.npz` holds all of them."""
        count = count or COUNT
        folder = ROOT / self.name
        folder.mkdir(exist_ok=True)
        mesh = self.combine()
        self.clear(mesh)
        mesh['v'] = (mesh['v']+self.origin)*.001
        for key in mesh:
            if key not in ('part', 'tress'):
                mesh[key] = mesh[key].astype(np.int32 if key == 'f' else np.float32)
            assert np.isfinite(mesh[key]).all()
        assert len(mesh['f']) <= 45000 and np.sum(mesh['part'] == 1) <= 12000, (len(mesh['f']), np.sum(mesh['part'] == 1))
        assert np.allclose(np.linalg.norm(mesh['n'], axis=1), 1, atol=1e-4)
        self.clear_faces(mesh)
        lower = lower(mesh) if lower else simplify(mesh)
        self.clear_faces(lower)
        (folder/'hair_full.npz').unlink(missing_ok=True)
        if count:
            np.savez_compressed(folder/'hair_full.npz', **mesh)
            mesh = self.fewer(mesh, count)
            self.clear_faces(mesh)
        np.savez_compressed(folder/'hair.npz', **mesh)
        np.savez_compressed(folder/'hair_lod1.npz', **lower)
        data = dict(name=self.name, label=label, gender=self.gender, head=head,
                    sources=sources, changes=changes, triangles=len(mesh['f']),
                    triangles_lod1=len(lower['f']), parts=['hair', 'flyaways', 'gold'],
                    swing='The scalp stays fixed. The free ends move with the swing weight.',
                    uv='V rises from root to tip. The images use straight alpha.',
                    hair_n='Red and green hold the direction of the strands. Use hair_flow 1.',
                    scalp='scalp_hair.png')
        print(data)
        (folder/'hair.json').write_text(json.dumps(data, indent=2)+'\n', encoding='utf8')
        (folder/'NOTICE.txt').write_text('\n'.join(
            f"{s['name']} is a MakeHuman asset by {', '.join(s['author'][:-1])} and {s['author'][-1]}.\n"
            f"The authors released it under {s['licence']}.\n{s['url']}\n" for s in sources)
            + '\n' + changes + '\n', encoding='utf8')
        (folder/'hair_rm.txi').write_text('hair_shader 1\nhair_rough 0.40\nhair_shine 1.0\n'
            'hair_root 0.12\nhair_inside 1.0\nhair_vary 0.7\nhair_flow 1\nhair_tint '+('0.44 0.40 0.37' if self.name == 'carth' else '0.50 0.45 0.41')+'\n',
            encoding='ascii')


def simplify(mesh):
    import ctypes
    import meshoptimizer as mo

    idx = np.ascontiguousarray(mesh['f'].flatten(), dtype=np.uint32)
    attr = np.ascontiguousarray(np.c_[mesh['uv'], mesh['n'], mesh['swing']], dtype=np.float32)
    weights = np.array([1.5, .28, .04, .04, .04, .25], np.float32)
    part = np.zeros(len(attr), np.uint8)
    part[mesh['f'].ravel()] = mesh['part'].repeat(3)
    dst = np.empty_like(idx)
    end = mo.simplify_with_attributes(dst, idx, mesh['v'], attr, weights,
                                      target_index_count=int(min(.3*len(idx), 3*11600)), target_error=ctypes.c_float(1.0))
    faces = dst[:end].reshape(-1,3)
    a, b, d = mesh['v'][faces].transpose(1,0,2)
    faces = faces[np.linalg.norm(np.cross(b-a,d-a),axis=1)>1.e-11]
    keep, new = np.unique(faces, return_inverse=True)
    result = {k: a[keep] for k, a in mesh.items() if k not in ('f', 'part')}
    result.update(f=new.astype(np.int32).reshape(-1, 3), part=part[faces[:,0]])
    return result
