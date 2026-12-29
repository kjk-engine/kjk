"""A cloth simulation on the graphics card. It lays the sheets of a garment in folds over a body.

    wool = Cloth(v, f, held, longer=..., bend=...)
    wool.settle(solids=[Solid(...)], seconds=2.0)

A sheet starts in its smooth form. `longer` says how much more cloth there is than this form needs, along the limb and around
it. Gravity and the stiffness of the cloth then decide where the folds lie. Points with `held` 1 do not move, which is
how belts, yokes, bands and boots hold the cloth.

The method is known as XPBD with small steps: lengths, bends and contacts are corrected one after the other in every small
step. Sides of triangles that share a point never move at the same time, so the result does not depend on chance.
"""
from __future__ import annotations

from functools import lru_cache

import numpy as np

from common import core
from processor import graphics

GRAVITY = 9.81


CODE = """
#define V(a,i) make_float3((a)[3*(i)],(a)[3*(i)+1],(a)[3*(i)+2])
#define PUT(a,i,q) {(a)[3*(i)]=(q).x;(a)[3*(i)+1]=(q).y;(a)[3*(i)+2]=(q).z;}
#define ME (blockIdx.x*blockDim.x+threadIdx.x)
__device__ __forceinline__ float3 operator+(float3 a,float3 b){return make_float3(a.x+b.x,a.y+b.y,a.z+b.z);}
__device__ __forceinline__ float3 operator-(float3 a,float3 b){return make_float3(a.x-b.x,a.y-b.y,a.z-b.z);}
__device__ __forceinline__ float3 operator*(float3 a,float b){return make_float3(a.x*b,a.y*b,a.z*b);}
__device__ __forceinline__ float dot(float3 a,float3 b){return a.x*b.x+a.y*b.y+a.z*b.z;}
__device__ __forceinline__ float3 cross(float3 a,float3 b){return make_float3(a.y*b.z-a.z*b.y,a.z*b.x-a.x*b.z,a.x*b.y-a.y*b.x);}
extern "C" {
__global__ void fall(int n,float dt,float slow,float gx,float gy,float gz,const float*x,float*v,float*p,const float*w,const float*start,const float*back){
  int i=ME; if(i>=n) return; float3 a=V(x,i);
  if(w[i]==0){PUT(p,i,a); PUT(v,i,make_float3(0,0,0)); return;}
  float3 u=(V(v,i)+make_float3(gx,gy,gz)*dt)*slow; a=a+u*dt;
  if(back[i]>0) a=a+(V(start,i)-a)*back[i];
  PUT(p,i,a); }
__global__ void lengths(int from,int to,float soft,const int*e,const float*rest,const float*w,float*p){
  int k=from+ME; if(k>=to) return; int a=e[2*k],b=e[2*k+1]; float wa=w[a],wb=w[b]; if(wa+wb==0) return;
  float3 d=V(p,b)-V(p,a); float l=sqrtf(dot(d,d))+1e-12f;
  float c=(l-rest[k]); c=c/((wa+wb+(c<0?soft:0.f))*l);
  float3 q=V(p,a)+d*(c*wa); PUT(p,a,q); q=V(p,b)-d*(c*wb); PUT(p,b,q); }
__global__ void bends(int from,int to,const int*q,const float*k,const float*want,const float*comp,const float*w,float*p){
  int c=from+ME; if(c>=to) return; float3 r=make_float3(0,0,0)-V(want,c); float s=comp[c];
  for(int i=0;i<4;i++){ int j=q[4*c+i]; r=r+V(p,j)*k[4*c+i]; s+=k[4*c+i]*k[4*c+i]*w[j]; }
  for(int i=0;i<4;i++){ int j=q[4*c+i]; if(w[j]==0) continue; float3 a=V(p,j)-r*(k[4*c+i]*w[j]/s); PUT(p,j,a); } }
__device__ float at(const float*g,int nx,int ny,int nz,float x,float y,float z){
  x=fminf(fmaxf(x,0.f),nx-1.001f); y=fminf(fmaxf(y,0.f),ny-1.001f); z=fminf(fmaxf(z,0.f),nz-1.001f);
  int i=(int)x,j=(int)y,k=(int)z; x-=i;y-=j;z-=k; const float*h=g+((size_t)i*ny+j)*nz+k; size_t a=(size_t)ny*nz,b=nz;
  return (1-x)*((1-y)*((1-z)*h[0]+z*h[1])+y*((1-z)*h[b]+z*h[b+1]))+x*((1-y)*((1-z)*h[a]+z*h[a+1])+y*((1-z)*h[a+b]+z*h[a+b+1])); }
__global__ void solid(int n,const float*g,int nx,int ny,int nz,float ox,float oy,float oz,float size,float wall,float rub,const float*x,const float*w,const float*more,float*p){
  int i=ME; if(i>=n||w[i]==0) return; float3 a=V(p,i); float X=(a.x-ox)/size,Y=(a.y-oy)/size,Z=(a.z-oz)/size;
  float d=at(g,nx,ny,nz,X,Y,Z), deep=wall+more[i]-d; if(deep<=0) return;
  float h=0.7f; float3 m=make_float3(at(g,nx,ny,nz,X+h,Y,Z)-at(g,nx,ny,nz,X-h,Y,Z),at(g,nx,ny,nz,X,Y+h,Z)-at(g,nx,ny,nz,X,Y-h,Z),at(g,nx,ny,nz,X,Y,Z+h)-at(g,nx,ny,nz,X,Y,Z-h));
  float l=sqrtf(dot(m,m)); if(l<1e-9f) return; m=m*(1/l); a=a+m*fminf(deep,0.004f);
  float3 t=a-V(x,i); t=t-m*dot(t,m); float s=sqrtf(dot(t,t))+1e-12f; a=a-t*fminf(rub*deep/s,1.f); PUT(p,i,a); }
__global__ void facing(int n,const int*from,const int*f,const float*p,float*out){
  int i=ME; if(i>=n) return; float3 s=make_float3(0,0,0);
  for(int k=from[i];k<from[i+1];k++){ float3 a=V(p,f[3*k]),b=V(p,f[3*k+1]),c=V(p,f[3*k+2]); s=s+cross(b-a,c-a); }
  float l=sqrtf(dot(s,s))+1e-20f; s=s*(1/l); PUT(out,i,s); }
__global__ void nearest(int n,int m,const int*up,const int*low,const float*p,int*to){
  int i=ME; if(i>=n) return; float3 a=V(p,up[i]); float best=1e9f; int at=low[0];
  for(int k=0;k<m;k++){ float3 d=V(p,low[k])-a; float l=dot(d,d); if(l<best){best=l;at=low[k];} } to[i]=at; }
__global__ void apart(int n,float room,const int*up,const int*to,const float*nor,const float*w,float*p,unsigned long long*push){
  int i=ME; if(i>=n) return; int a=up[i],b=to[i]; float3 d=V(p,a)-V(p,b),m=V(nor,b); float l=dot(d,d); if(l>9e-4f) return;
  float deep=fminf(room-dot(d,m),0.004f); if(deep<=0) return; float wa=w[a],wb=w[b]; if(wa+wb==0) return; float c=deep/(wa+wb);
  float3 q=V(p,a)+m*(c*wa); PUT(p,a,q);
  for(int k=0;k<3;k++) atomicAdd(push+3*b+k,(unsigned long long)(long long)rint((double)(-(k==0?m.x:k==1?m.y:m.z)*c*wb*0.25f)*1e12)); }
__global__ void pushed(int n,unsigned long long*push,float*p){
  int i=ME; if(i>=n||push[i]==0) return; p[i]+=(float)((double)(long long)push[i]*1e-12); push[i]=0; }
__global__ void around(int n,int ny,int nz,float ox,float oy,float oz,float size,int m,const float*t,float*out){
  int i=ME; if(i>=n) return; float3 p=make_float3(ox+size*(i/(ny*nz)),oy+size*(i/nz%ny),oz+size*(i%nz)); float s=0;
  for(int k=0;k<m;k++){ float3 a=V(t,3*k)-p,b=V(t,3*k+1)-p,c=V(t,3*k+2)-p; float A=sqrtf(dot(a,a)),B=sqrtf(dot(b,b)),C=sqrtf(dot(c,c));
    s+=atan2f(dot(a,cross(b,c)),A*B*C+dot(a,b)*C+dot(b,c)*A+dot(c,a)*B); }
  out[i]=s/6.2831853f; }
__global__ void done(int n,float dt,float most,float*x,float*v,const float*p,const float*w){
  int i=ME; if(i>=n) return; if(w[i]==0) return; float3 u=(V(p,i)-V(x,i))*(1/dt); float l=sqrtf(dot(u,u)); if(l>most) u=u*(most/l); PUT(v,i,u);
  float3 q=V(p,i); PUT(x,i,q); }
}
"""


@lru_cache(maxsize=1)
def kernels() -> dict:
    """The small programs for the graphics card."""
    cp = graphics()

    m = cp.RawModule(code=CODE)
    return {k: m.get_function(k) for k in ("fall", "lengths", "bends", "solid", "facing", "nearest", "apart", "pushed", "around", "done")}


def run(name: str, count: int, *a) -> None:
    kernels()[name](((count + 255) // 256,), (256,), a)


def colours(items: np.ndarray, n: int, seed: int = 0) -> list[np.ndarray]:
    """Groups of items in which no two items share a point."""
    rng = np.random.default_rng(seed)
    left = np.arange(len(items))
    out = []
    while len(left):
        # Every point takes the item with the lowest random number. An item that wins at all its points joins the group.
        group, rest = [], left
        used = np.zeros(n, bool)
        for _ in range(12):
            ok = ~used[items[rest]].any(1)
            some = rest[ok]
            if not len(some):
                break
            key = rng.permutation(len(some))
            best = np.full(n, len(some) + 1)
            np.minimum.at(best, items[some].ravel(), np.repeat(key, items.shape[1]))
            win = (best[items[some]] == key[:, None]).all(1)
            group.append(some[win])
            used[items[some[win]].ravel()] = True
            rest = some[~win]
        g = np.concatenate(group)
        out.append(g)
        keep = np.ones(len(items), bool)
        keep[g] = False
        left = left[keep[left]]
    # Tiny groups cost as much time as large ones, so they are left to the end of the list by size.
    return sorted(out, key=len, reverse=True)


def within(v, f, lo, size, grid: float) -> np.ndarray:
    """Which places of a grid lie inside a surface. It counts how far the surface wraps around each place, so holes and open ends do no harm."""
    cp = graphics()

    from light import simplify

    if len(f) > 9000:
        k, _ = simplify(v, f, core.normals(v, f), 8000, 0.0)
        f = k if len(k) > 1000 else f
    t = cp.asarray(v[f], cp.float32)
    small = (np.asarray(size) + 1) // 2 + 1
    out = cp.zeros(int(np.prod(small)), cp.float32)
    lo = [np.float32(q) for q in lo]
    run("around", len(out), np.int32(len(out)), np.int32(small[1]), np.int32(small[2]), *lo, np.float32(2 * grid), np.int32(len(f)), t, out)
    a = out.get().reshape(small) > 0.5
    return a.repeat(2, 0).repeat(2, 1).repeat(2, 2)[: size[0], : size[1], : size[2]]


class Solid:
    """The space around a closed body as a grid of distances, so that cloth can be kept outside of it."""

    def __init__(self, v, f, wall: float = 0.004, grid: float = 0.005, reach: float = 0.04, rub: float = 0.4, box=None, whole_box: bool = False) -> None:
        cp = graphics()
        from scipy.ndimage import distance_transform_edt

        self.wall, self.rub, self.grid = wall, rub, grid
        lo, hi = (v.min(0), v.max(0)) if box is None else box
        if not whole_box:
            lo, hi = np.maximum(lo, v.min(0)) - reach, np.minimum(hi, v.max(0)) + reach
        size = np.ceil((hi - lo) / grid).astype(int) + 1
        self.lo, self.size = lo, size
        q, n = dense(v, f, 0.7 * grid)
        ok = ((q > lo) & (q < hi)).all(1)
        q, n = q[ok], n[ok]
        shell = np.zeros(size, bool)
        shell[tuple(np.round((q - lo) / grid).astype(int).T)] = True
        # A body that the box cuts off is closed at the walls of the box before the inside is filled.
        full = within(v, f, lo, size, grid)
        near = distance_transform_edt(~shell) * grid
        far = np.where(full, -near, near).astype(np.float32)
        i = np.nonzero(near < 3 * grid)
        p = np.stack(i, 1) * grid + lo
        d, k = core.B.cKDTree(q).query(p, k=4, workers=8)
        side = ((p[:, None] - q[k]) * n[k]).sum(2)
        w = 1 / (d + 0.15 * grid) ** 2
        s = (side * w).sum(1) / w.sum(1)
        # Close to the surface the flat distance is exact. Further away the straight distance with its sign is better.
        t = np.clip(d[:, 0] / grid - 1, 0, 1)
        far[i] = (1 - t) * s + t * np.where(s < 0, -1, 1) * d[:, 0]
        self.field = far.astype(np.float32)
        self.at = cp.asarray(self.field)


def dense(v, f, step: float):
    """Points spread closely over all triangles, with their smooth normals."""
    vn = core.normals(v, f)
    long = np.linalg.norm(np.stack([v[f[:, i]] - v[f[:, (i + 1) % 3]] for i in range(3)], 1), axis=2).max(1)
    count = np.clip(np.ceil(long / step).astype(int), 1, 64)
    out, nor = [], []
    for c in np.unique(count):
        g = f[count == c]
        i, j = np.meshgrid(np.arange(c + 1), np.arange(c + 1), indexing="ij")
        ok = i + j <= c
        b = np.stack([i[ok], j[ok], c - i[ok] - j[ok]], 1) / c
        out.append(np.einsum("bk,gkx->gbx", b, v[g]).reshape(-1, 3))
        nor.append(np.einsum("bk,gkx->gbx", b, vn[g]).reshape(-1, 3))
    return np.concatenate(out), core.unit(np.concatenate(nor))


class Cloth:
    """Sheets that move. All of them are one list of points and triangles.

    held      0 to 1 for each point. 1 stays, and numbers between are pulled back softly.
    longer    points x 2: the share of additional length along `along` and around it.
    along     points x 3: the direction of the limb.
    bend      the stiffness against bending in newton metres. Thin cotton has about 1e-5 and heavy wool 1e-4.
    flat      0 keeps the bends of the start as they are, and 1 wants the cloth flat.
    """

    def __init__(self, v, f, held, along=None, longer=None, bend=4e-5, flat=0.6, mass: float = 0.35, seed: int = 1) -> None:
        cp = graphics()

        self.f, self.n, self.cp = f, len(v), cp
        self.start = np.asarray(v, float)
        self.held = np.asarray(held, float)
        real = lambda a: cp.asarray(np.ascontiguousarray(a), cp.float32)  # noqa: E731
        whole = lambda a: cp.asarray(np.ascontiguousarray(a), cp.int32)  # noqa: E731
        self.real, self.whole = real, whole
        area = np.linalg.norm(np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]]), axis=1) / 2
        m = np.maximum(np.bincount(f.ravel(), np.repeat(area / 3, 3), len(v)) * mass, 1e-9)
        self.x, self.v, self.w = real(v), cp.zeros((len(v), 3), cp.float32), real(np.where(self.held > 0.999, 0, 1 / m))
        # Lengths
        e = np.unique(np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1), axis=0)
        d = v[e[:, 1]] - v[e[:, 0]]
        rest = np.linalg.norm(d, axis=1)
        if longer is not None:
            lo = np.asarray(longer, float)[e].mean(1)
            a = core.unit(np.asarray(along, float)[e].mean(1)) if along is not None else np.zeros_like(d)
            on = (d * a).sum(1)
            rest = np.sqrt((1 + lo[:, 1]) ** 2 * np.maximum((d * d).sum(1) - on**2, 0) + (1 + lo[:, 0]) ** 2 * on**2)
        c = colours(e, len(v), seed)
        self.ends = np.r_[0, np.cumsum([len(k) for k in c])]
        self.edge, self.rest = e[np.concatenate(c)], rest[np.concatenate(c)]
        self.gedge, self.grest = whole(self.edge), real(self.rest)
        # Bends: for two triangles with a common side, the well known sum over four points that is zero when they are flat.
        q, k, size = bends(v, f)
        c = colours(q, len(v), seed + 1)
        self.turns = np.r_[0, np.cumsum([len(i) for i in c])]
        q, k, size = (a[np.concatenate(c)] for a in (q, k, size))
        stiff = np.broadcast_to(np.asarray(bend, float), (len(v),))[q[:, :2]].mean(1)
        want = np.einsum("qk,qkx->qx", k, v[q]) * (1 - np.broadcast_to(np.asarray(flat, float), (len(v),))[q[:, :2]].mean(1))[:, None]
        # The energy is half of 3 * bend / area * |sum|^2.
        self.quad, self.share, self.want, self.soft = whole(q), real(k), real(want), size / (3 * np.maximum(stiff, 1e-12))
        order = np.argsort(f.ravel(), kind="stable")
        self.fan, self.fans = whole(f[order // 3]), whole(np.r_[0, np.cumsum(np.bincount(f.ravel(), minlength=len(v)))])
        self.pairs = []

    def over(self, upper: np.ndarray, lower: np.ndarray, room: float) -> None:
        """The points `upper` stay outside the sheet that the points `lower` belong to, at least `room` metres away."""
        self.pairs.append((self.whole(upper), self.whole(lower), room, self.whole(np.zeros(len(upper)))))

    def settle(self, solids=(), seconds: float = 2.0, steps: int = 1200, damp: float = 3.0, pull: float = 60.0, press: float = 0.0, shake: float = 0.0, seed: int = 3, still: float = 0.35, gravity=(0, -GRAVITY, 0), more=None) -> dict:
        """Lets the cloth fall. `damp` slows it down, and grows at the end over the share `still` of the time, so that it comes to rest.

        `press` lets the cloth be pressed together a little without a fold. `more` is additional room to the solids for each point.
        """
        cp = self.cp
        i32, f32 = np.int32, np.float32
        n, dt = self.n, seconds / steps
        if shake:
            up = waves(self.start, seed) * shake * (1 - self.held)
            self.x = self.x + self.real(core.normals(self.x.get().astype(float), self.f) * up[:, None])
        soft = np.where((self.held > 0) & (self.held < 0.999), 1 - np.exp(-pull * self.held**2 * dt), 0)
        start, back, comp = self.real(self.start), self.real(soft), self.real(self.soft / dt**2)
        extra = self.real(np.zeros(n) if more is None else more)
        x, v, w = self.x, self.v, self.w
        p = x.copy()
        nor = cp.zeros_like(x)
        # Several upper points can push the same lower point. Their pushes are added as whole numbers, in 1e-12 m, and applied afterwards. The
        # order of the points then makes no difference, so the same garment comes out equal to the last bit each time.
        push = cp.zeros(3 * n, np.uint64)
        for s in range(steps):
            t = s / steps
            slow = np.exp(-(damp + (40 * max(t - 1 + still, 0) / still)) * dt)
            run("fall", n, i32(n), f32(dt), f32(slow), *(f32(g) for g in gravity), x, v, p, w, start, back)
            for a, b in zip(self.ends[:-1], self.ends[1:]):
                run("lengths", b - a, i32(a), i32(b), f32(press / dt**2), self.gedge, self.grest, w, p)
            for a, b in zip(self.turns[:-1], self.turns[1:]):
                run("bends", b - a, i32(a), i32(b), self.quad, self.share, self.want, comp, w, p)
            for k, (up, low, room, to) in enumerate(self.pairs):
                if s % 8 == 0:
                    if k == 0:
                        run("facing", n, i32(n), self.fans, self.fan, p, nor)
                    run("nearest", len(up), i32(len(up)), i32(len(low)), up, low, p, to)
                run("apart", len(up), i32(len(up)), f32(room), up, to, nor, w, p, push)
                run("pushed", 3 * n, i32(3 * n), push, p)
            for b in solids:
                run("solid", n, i32(n), b.at, *(i32(k) for k in b.at.shape), *(f32(k) for k in b.lo), f32(b.grid), f32(b.wall), f32(b.rub), x, w, extra, p)
            run("done", n, i32(n), f32(dt), f32(3.0), x, v, p, w)
        y = self.points()
        e = np.linalg.norm(y[self.edge[:, 0]] - y[self.edge[:, 1]], axis=1) / np.maximum(self.rest, 1e-9)
        return {"stretch": float(np.quantile(e, 0.999)), "short": float(np.quantile(e, 0.01)), "speed": float(np.linalg.norm(v.get(), axis=1).max()), "moved": float(np.linalg.norm(y - self.start, axis=1).max())}

    def points(self) -> np.ndarray:
        return self.x.get().astype(float)


def bends(v, f):
    """For each side between two triangles: its two ends and the two points across, and their shares."""
    n = len(v)
    e = np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]])
    other = np.concatenate([f[:, 2], f[:, 0], f[:, 1]])
    code = np.sort(e, 1) @ np.array([n, 1])
    order = np.argsort(code, kind="stable")
    c = code[order]
    i = np.nonzero(c[1:] == c[:-1])[0]
    a, b = order[i], order[i + 1]
    p0, p1, p2, p3 = e[a, 0], e[a, 1], other[a], other[b]
    e0 = v[p1] - v[p0]
    long = np.linalg.norm(e0, axis=1)
    cot = lambda x, y: np.clip((x * y).sum(1) / np.maximum(np.linalg.norm(np.cross(x, y), axis=1), 1e-12), -5, 5)  # noqa: E731
    c01, c02 = cot(e0, v[p2] - v[p0]), cot(e0, v[p3] - v[p0])
    c03, c04 = cot(-e0, v[p2] - v[p1]), cot(-e0, v[p3] - v[p1])
    k = np.stack([c03 + c04, c01 + c02, -c01 - c03, -c02 - c04], 1)
    area = 0.5 * (np.linalg.norm(np.cross(e0, v[p2] - v[p0]), axis=1) + np.linalg.norm(np.cross(e0, v[p3] - v[p0]), axis=1))
    ok = long > 1e-7
    return np.stack([p0, p1, p2, p3], 1)[ok], k[ok], np.maximum(area[ok], 1e-9)


def waves(v, seed: int, size: float = 0.045):
    """Soft random bumps between -1 and 1, so that folds start at places that no two garments share."""
    rng = np.random.default_rng(seed)
    out = np.zeros(len(v))
    for _ in range(24):
        k = core.unit(rng.normal(size=3)) * 2 * np.pi / (size * rng.uniform(0.6, 1.8))
        out += np.sin(v @ k + rng.uniform(0, 2 * np.pi))
    return out / np.abs(out).max()
