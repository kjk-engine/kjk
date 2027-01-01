"""Fewer triangles for a finished hair style with the same look.

A style is made of many strips of hair that lie over one another. This module looks at the hair from many sides and works in five steps.

1. It cuts off the ends and the sides of strips that never show.
2. It keeps only the points of a strip that its curve needs.
3. It takes out whole strips one after another until the wanted number of triangles is reached. The first ones to go are those that nobody misses, because hair
   that looks the same lies directly under them. Directions from which cameras look more often count more.
4. It puts back the strips that cover spots of skin best. The third step looks at one strip at a time, so several small gaps can join into a spot there.
5. It reduces the metal parts.

The ponytails and the locks in front of the ears move, so what they cover does not count as hidden.
"""
import ctypes

import numpy as np
from scipy.spatial import cKDTree

from mesh import quads, tris, unit

# The size of a pixel, the distance of the samples on the hair, and the number of pixels across. Millimetres.
FINE, COARSE = (.35, .17, 1000), (.5, .25, 700)
VIEWS = (160, 70)
ALWAYS = 100.  # a piece with this weight stays, also where nothing shows it
START = 12., 5.  # how many millimetres of a strip are its start, and how much it counts when they come to light. A start looks like a cut.
HANGS = .45  # a strip with a point that swings more than this hangs free
SPOTS = 1000.  # how much skin may come to light, as `Eyes.spots` counts it


def looks(count, low=-50.):
    """Directions from the head to the cameras, spread evenly, without those from far below."""
    k = np.arange(4*count)+.5
    y = 1-2*k/(4*count)
    a = np.pi*(1+5**.5)*k
    d = np.stack([np.sqrt(1-y*y)*np.cos(a), y, np.sqrt(1-y*y)*np.sin(a)], 1)
    d = d[(y > np.sin(np.radians(low))) & (y < .999)]
    return d[::max(1, len(d)//count)]


def often(d):
    """How much a direction counts. Cameras are mostly near the height of the head, and a talking face is seen from the front."""
    high = np.degrees(np.arcsin(d[1]))
    return (.3+.7*np.exp(-((high-10)/32)**2))*(1+.7*max(d[2], 0))


def needed(p, n, tol, turn):
    """The fewest places of a strip, so that no dropped point is farther than its `tol` from the line between its neighbours and no normal is off by more than `turn` degrees.

    `p` has the places along the strip first, then the points across it."""
    m = len(p)
    if m <= 2:
        return np.arange(m)
    step = np.r_[0, np.cumsum(np.linalg.norm(np.diff(p.mean(1), axis=0), axis=1))]
    best, prev = [0]+[10**9]*(m-1), [0]*m
    least = np.cos(np.radians(turn))
    for j in range(1, m):
        for i in range(j-1, -1, -1):
            if best[i]+1 >= best[j]:
                continue
            if j-i > 1:
                w = ((step[i+1:j]-step[i])/max(step[j]-step[i], 1e-9))[:, None, None]
                if (np.linalg.norm(p[i]*(1-w)+p[j]*w-p[i+1:j], axis=2) > tol[i+1:j]).any() or np.sum(unit(n[i]*(1-w)+n[j]*w)*n[i+1:j], 2).min() < least:
                    continue
            best[j], prev[j] = best[i]+1, i
    out = [m-1]
    while out[-1]:
        out.append(prev[out[-1]])
    return np.array(out[::-1])


class Strips:
    """The strips of a style. `size` is the number of points of each piece in the order of the mesh."""

    def __init__(self, mesh, size, origin):
        self.mesh, self.v = mesh, mesh['v'].astype(float)*1000-origin
        self.first = np.r_[0, np.cumsum(size)]
        self.piece = np.repeat(np.arange(len(size)), size)[mesh['f'][:, 0]]
        order = np.argsort(self.piece, kind='stable')
        cut = np.searchsorted(self.piece[order], np.arange(len(size)+1))
        self.shape, self.flip, self.part, self.rest = [], [], np.zeros(len(size), int), []
        for k, count in enumerate(size):
            f = mesh['f'][order[cut[k]:cut[k+1]]]
            grid = None
            self.part[k] = mesh['part'][order[cut[k]]] if len(f) else 0
            for rows in range(2, 40):
                if len(f) and count % rows == 0 and 2*(rows-1)*(count//rows-1) == len(f):
                    ids = self.first[k]+np.arange(count).reshape(rows, -1)
                    want = tris(quads(ids))
                    if np.array_equal(want, f) or np.array_equal(want[:, ::-1], f):
                        grid = rows, count//rows, not np.array_equal(want, f)
                        break
            # A piece that is no grid of points, such as metal or the woven parts of a plait, is reduced in another way.
            if grid is None and len(f):
                self.rest.append(k)
            self.shape.append(grid[:2] if grid else (0, 0))
            self.flip.append(bool(grid and grid[2]))
        # Hair above a tie gives way a little, but it covers the skin like the still hair. Only what hangs free is apart.
        tress = np.where(mesh['swing'] > HANGS, mesh['tress'], 0)
        self.tress = np.array([int(tress[a:b].max()) if b > a else 0 for a, b in zip(self.first[:-1], self.first[1:])])
        middle = np.array([self.v[a:b, 0].mean() if b > a else 0. for a, b in zip(self.first[:-1], self.first[1:])])
        # The hair on the head is one group. Each ponytail and the locks of each side are groups of their own, because they move.
        # Metal belongs to none of them, because it always stays.
        self.group = np.where(self.part == 2, -1, np.where(self.tress == 0, 0, 2*self.tress-(middle > 0)))
        self.rows = [np.arange(a) for a, _ in self.shape]
        self.cols = [np.arange(b) for _, b in self.shape]
        self.keep = np.array([a > 0 for a, _ in self.shape])
        # How near each point is to the start of its strip, from 1 to 0.
        self.start = np.zeros(len(self.v))
        for k in np.flatnonzero(self.keep):
            q = self.grid(k, self.v)
            far = np.linalg.norm(q-q[:, :1], axis=2).min(0)
            self.start[self.first[k]:self.first[k+1]] = np.tile(np.clip(1.5-far/START[0], 0, 1), len(q))

    def faces(self, k):
        ids = self.first[k]+self.rows[k][:, None]*self.shape[k][1]+self.cols[k][None]
        f = tris(quads(ids))
        return f[:, ::-1] if self.flip[k] else f

    def cost(self, k):
        return 2*(len(self.rows[k])-1)*(len(self.cols[k])-1)

    def count(self):
        return sum(self.cost(k) for k in np.flatnonzero(self.keep))

    def grid(self, k, what):
        q = what[self.first[k]:self.first[k+1]].reshape(*self.shape[k], *what.shape[1:])
        return q[self.rows[k]][:, self.cols[k]]

    def straighten(self, tol, turn, metal=False, only=True):
        """Drops the points that the curves do not need. Hair near metal has to be more exact, because it would come out through the metal."""
        tol = np.full(len(self.v), tol)
        if not metal and (self.mesh['part'] == 2).any():
            near = cKDTree(self.v[np.unique(self.mesh['f'][self.mesh['part'] == 2])]).query(self.v)[0]
            tol *= np.clip((near-3)/6, .15, 1)
        for k in np.flatnonzero(self.keep & ((self.part == 2) == metal) & only):
            p, n, near = self.grid(k, self.v), self.grid(k, self.mesh['n']), self.grid(k, tol)
            self.cols[k] = self.cols[k][needed(p.transpose(1, 0, 2), n.transpose(1, 0, 2), near.T, turn)]
            if len(self.rows[k]) > 2:
                self.rows[k] = self.rows[k][needed(p, n, near, turn)]


class Eyes:
    """Looks at the hair from many sides. `alpha` is the picture that cuts out the strands, and `skin` the points and faces of the head."""

    def __init__(self, strips, alpha, skin, seed=1):
        import torch

        self.t, self.s, self.alpha, self.skin = torch, strips, alpha, skin
        self.dev = 'cuda' if torch.cuda.is_available() else 'cpu'
        self.rng = np.random.default_rng(seed)
        self.kept = {}
        # For each view the pixels around which the whole hair is closed. `missed` finds them when it runs for the first time.
        self.closed = []

    def samples(self, v, f, step, uv=None):
        a, b, d = v[f].transpose(1, 0, 2)
        area = .5*np.linalg.norm(np.cross(b-a, d-a), axis=1)
        i = np.repeat(np.arange(len(f)), np.maximum(np.ceil(area/step**2).astype(int), 3))
        x, y = self.rng.random(len(i)), self.rng.random(len(i))
        over = x+y > 1
        x[over], y[over] = 1-x[over], 1-y[over]
        w = np.stack([1-x-y, x, y], 1)
        p = (v[f[i]]*w[..., None]).sum(1)
        if uv is not None:
            u, size = (uv[f[i]]*w[..., None]).sum(1), self.alpha.shape[0]
            ok = self.alpha[((1-u[:, 1])*size).astype(int) % size, (u[:, 0]*size).astype(int) % size] > 110
            p, i = p[ok], i[ok]
        return p.astype(np.float32), i

    def views(self, group, count, quality):
        """Goes through the views of a group. Gives for each view the triangle in front of each pixel with its depth, a function that finds the one behind it, all points with their pixels, and how much the view counts."""
        torch, (pixel, step, size) = self.t, quality
        if quality is COARSE and group in self.kept:
            f, owner, p, i = self.kept[group]
        else:
            ks = np.flatnonzero(self.s.keep & (self.s.group == group))
            faces = [self.s.faces(k) for k in ks]
            owner = np.repeat(ks, [len(f) for f in faces])
            f = np.concatenate(faces)
            p, i = self.samples(self.s.v, f, step, self.s.mesh['uv'])
            if group == 0:
                q, own = self.samples(*self.skin, step)
                p, i = np.concatenate([p, q]), np.r_[i, len(f)+own]
            p, i = torch.tensor(p, device=self.dev), torch.tensor(i, device=self.dev)
            # The strips keep their form from here on, and only their number falls.
            if quality is COARSE:
                self.kept[group] = f, owner, p, i
        here = torch.tensor(np.r_[self.s.keep[owner], np.ones(len(self.skin[1]), bool)], device=self.dev)[i]
        p, i = p[here], i[here]
        who = torch.tensor(np.r_[owner, np.full(len(self.skin[1]), -1)], device=self.dev)
        middle = (p.max(0)[0]+p.min(0)[0])/2

        def run():
            for d in looks(count):
                r = unit(np.cross([0, 1, 0], d))
                q = (p-middle)@torch.tensor(np.stack([r, np.cross(d, r), d]), device=self.dev, dtype=torch.float32).T
                x, y = (q[:, 0]/pixel+size/2).long(), (q[:, 1]/pixel+size/2).long()
                ok = (x >= 0) & (x < size) & (y >= 0) & (y < size)
                at, key = (y*size+x)[ok], (((q[:, 2]+500)*200).long()*(1 << 20)+i)[ok]
                front = torch.full((size*size,), -1, device=self.dev, dtype=torch.int64).scatter_reduce_(0, at, key, 'amax')

                def behind():
                    """The next strip or the skin behind the front one."""
                    own = who[key & ((1 << 20)-1)]
                    other = own != who[front[at] & ((1 << 20)-1)]
                    return torch.full_like(front, -1).scatter_reduce_(0, at[other], key[other], 'amax')
                yield front, behind, at, key, often(d)
        return f, owner, run()

    def shown(self, group):
        """The pixels that each triangle fills in its best view."""
        f, owner, run = self.views(group, VIEWS[0], FINE)
        size = len(f)+len(self.skin[1])
        count = lambda x: self.t.bincount(x[x >= 0] & ((1 << 20)-1), minlength=size)  # noqa: E731
        best = self.t.zeros(size, device=self.dev, dtype=self.t.int64)
        for front, *_ in run:
            best = self.t.maximum(best, count(front))
        return owner, best[:len(f)].cpu().numpy()

    def missed(self, group):
        """How much the picture changes when a strip is gone, for each strip."""
        torch, mesh = self.t, self.s.mesh
        f, owner, run = self.views(group, VIEWS[1], COARSE)
        gpu = lambda x: torch.tensor(np.concatenate([x, np.zeros((1, *x.shape[1:]))]), device=self.dev, dtype=torch.float32)  # noqa: E731
        normal, place, depth = gpu(unit(mesh['n'][f].mean(1))), gpu(mesh['strand'][f].mean(1)), gpu(mesh['depth'][f].mean(1))
        start = gpu(START[1]*self.s.start[f].mean(1))
        along = []
        for k in dict.fromkeys(owner.tolist()):
            q = self.s.grid(k, self.s.v)
            d = unit(np.diff(q, axis=1))
            along.append(np.repeat((d[:-1]+d[1:]).reshape(-1, 3), 2, axis=0))
        along = gpu(unit(np.concatenate(along)))
        who = torch.tensor(owner, device=self.dev)
        first, wide = group == 0 and not self.closed, COARSE[2]
        out = torch.zeros(len(self.s.keep), device=self.dev, dtype=torch.float64)
        for view, (front, behind, _, _, much) in enumerate(run):
            back = behind()
            if first:
                hairy = ((front >= 0) & ((front & ((1 << 20)-1)) < len(f))).float().reshape(1, 1, wide, wide)
                self.closed.append(torch.nn.functional.avg_pool2d(hairy, 15, 1, 7).reshape(-1) > .93)
            full = torch.nonzero(front >= 0)[:, 0]
            a, b = front[full] & ((1 << 20)-1), back[full]
            hair = a < len(f)
            a, b = a[hair], b[hair]
            z = (front[full][hair] >> 20)/200.
            bare = b < 0
            under = b & ((1 << 20)-1)
            skin = (under >= len(f)) & ~bare
            j = torch.where(bare | skin, torch.full_like(b, len(f)), under)
            gap = z-(b >> 20)/200.
            change = .15+1.2*(1-(normal[a]*normal[j]).sum(1))+.8*(1-(along[a]*along[j]).sum(1).abs())+.8*(place[a]-place[j]).abs()+.8*(depth[a]-depth[j]).abs()+.5*(gap/4).clamp(0, 1)+(start[j]-start[a]).clamp(min=0)
            # Skin that lies under the hair may not come to light. At the hairline a single hair less is no fault.
            naked = 1.8+7.2*self.closed[view][full][hair].float() if group == 0 else change
            change = torch.where(skin, naked, torch.where(bare, torch.full_like(change, 1.2), change))
            out.index_add_(0, who[a], much*change.double())
        return out.cpu().numpy()

    def spots(self, before):
        """How much of the skin that has come to light each lost strip would cover. `before` are the strips from before. Spots count more than fine gaps between hairs."""
        torch, now = self.t, self.s.keep
        self.s.keep = before
        f, owner, run = self.views(0, VIEWS[1], COARSE)
        self.s.keep = now
        size = COARSE[2]
        who = torch.tensor(np.r_[owner, np.full(len(self.skin[1]), len(now))], device=self.dev)
        here = torch.tensor(np.r_[now, True], device=self.dev)
        out, area = torch.zeros(len(now)+1, device=self.dev, dtype=torch.float64), 0.
        for front, _, at, key, much in run:
            own = who[key & ((1 << 20)-1)]
            left = torch.full_like(front, -1).scatter_reduce_(0, at[here[own]], key[here[own]], 'amax')
            skin = lambda x: (x >= 0) & ((x & ((1 << 20)-1)) >= len(f))  # noqa: E731
            bare = skin(left) & ~skin(front)
            thick = torch.nn.functional.avg_pool2d(bare.float().reshape(1, 1, size, size), 7, 1, 3).reshape(-1)*bare
            area += much*float((thick**2).sum())
            lost = ~here[own] & (key > left[at])
            out.index_add_(0, own[lost], much*(thick[at[lost]]**2).double())
        return out[:-1].cpu().numpy(), area


def metal(mesh, f, share, error):
    """Fewer triangles for a metal part. `error` is the most that its form may change, in millimetres."""
    import meshoptimizer as mo

    ids, g = np.unique(f, return_inverse=True)
    v = np.ascontiguousarray(mesh['v'][ids], np.float32)
    idx = np.ascontiguousarray(g.ravel(), np.uint32)
    attr = np.ascontiguousarray(np.c_[mesh['uv'][ids], mesh['n'][ids]], np.float32)
    dst = np.empty_like(idx)
    end = mo.simplify_with_attributes(dst, idx, v, attr, np.array([.2, .2, .1, .1, .1], np.float32), target_index_count=int(share*len(idx))//3*3,
                                      target_error=ctypes.c_float(error*.001/np.ptp(v, axis=0).max()))
    return ids[dst[:end].reshape(-1, 3)]


def fewer(mesh, size, origin, alpha, skin, count, *, tol=.4, turn=14., weight=None, rounds=9, back=.06, say=print):
    """The same mesh with at most `count` triangles. `weight` gives a factor for how much each strip counts, and `back` the share of the triangles that go to spots of skin."""
    s = Strips(mesh, size, origin)
    eyes = Eyes(s, alpha, skin)
    weight = np.ones(len(size)) if weight is None else weight
    s.straighten(.12, 20, metal=True)
    metals = [metal(mesh, mesh['f'][s.piece == k], *((.3, .25) if s.part[k] == 2 else (.14, .7))) for k in s.rest]
    room = count-sum(len(f) for f in metals)
    say(f'{len(mesh["f"])} triangles. The metal now has {[s.cost(k) for k in np.flatnonzero(s.part == 2) if s.keep[k]]+[len(m) for m in metals]}.')
    groups = np.unique(s.group[s.keep & (s.part != 2)])
    for g in groups:
        owner, best = eyes.shown(g)
        for k in np.unique(owner):
            if weight[k] >= ALWAYS:
                continue
            show = (best[owner == k] > 2).reshape(len(s.rows[k])-1, len(s.cols[k])-1, 2).any(2)
            if not show.any():
                s.keep[k] = False
                continue
            a, b = np.flatnonzero(show.any(1)), np.flatnonzero(show.any(0))
            s.rows[k], s.cols[k] = s.rows[k][a[0]:a[-1]+2], s.cols[k][b[0]:b[-1]+2]
    say(f'{s.count()} triangles in {s.keep.sum()} strips after the hidden parts are gone')
    always = weight >= ALWAYS
    s.straighten(tol, turn, only=~always)
    # Other hair hides most of these pieces, so they may be coarser.
    s.straighten(3*tol, 2.5*turn, only=always)
    start, before = s.count(), s.keep.copy()
    full, room = room, room-int(back*count)
    say(f'{start} triangles with the points that the curves need')
    for r in range(rounds):
        over = s.count()-(room+(start-room)*(1-(r+1)/rounds)**1.3)
        if s.count() <= room:
            break
        score = np.full(len(size), np.inf)
        for g in groups:
            m = s.keep & (s.group == g)
            score[m] = eyes.missed(g)[m]
        score[always] = np.inf
        cost = np.array([s.cost(k) if s.keep[k] else 1 for k in range(len(size))])
        for k in np.argsort(score*weight/cost):
            if over <= 0 or not np.isfinite(score[k]):
                break
            s.keep[k] = False
            over -= cost[k]
        say(f'round {r+1}: {s.count()} triangles in {s.keep.sum()} strips')
    for _ in range(16):
        cover, area = eyes.spots(before)
        say(f'spots of skin {area:.1f}')
        cost = np.array([s.cost(k) if before[k] else 1 for k in range(len(size))])
        good, more = cover/cost, 0
        for k in np.argsort(-good):
            # The strips over one spot compete, so only a few go back before the next look.
            if good[k] < max(.5*good.max(), 1e-6) or more > back*count/8:
                break
            if s.count()+cost[k] <= full:
                s.keep[k] = True
                more += cost[k]
        if not more:
            break
    if area > SPOTS:
        raise ValueError(f'too much skin shows with {count} triangles')
    ks = np.flatnonzero(s.keep)
    f = np.concatenate([*(s.faces(k) for k in ks), *metals])
    part = np.concatenate([*(np.full(s.cost(k), s.part[k]) for k in ks), *(np.full(len(m), s.part[k]) for k, m in zip(s.rest, metals))]).astype(np.uint8)
    # A strip that ends in a point has triangles without any area there.
    a, b, d = (mesh['v'][f[:, k]] for k in range(3))
    solid = np.linalg.norm(np.cross(b-a, d-a), axis=1) > 1e-11
    f, part = f[solid], part[solid]
    ids, g = np.unique(f, return_inverse=True)
    out = {key: a[ids] for key, a in mesh.items() if key not in ('f', 'part')}
    return dict(out, f=g.reshape(-1, 3).astype(np.int32), part=part), s
