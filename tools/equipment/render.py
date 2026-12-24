"""Draws meshes without a window, on the graphics card. It is used for quick pictures and for the tests of the fit.

`Renderer.look` makes a lit picture. `Renderer.numbers` tells for every pixel which triangle is in front, and from which
side it is seen. The test programs count those pixels.
"""
from __future__ import annotations

import moderngl
import sys

import numpy as np
from PIL import Image

VS = """#version 430
in vec3 at; in vec3 nor; in vec2 uv; in vec4 col;
uniform mat4 cam; out vec3 p; out vec3 n; out vec2 t; out vec4 c;
void main(){ p=at; n=nor; t=uv; c=col; gl_Position=cam*vec4(at,1); }"""
FS = """#version 430
in vec3 p; in vec3 n; in vec2 t; in vec4 c; out vec4 o;
uniform vec3 eye; uniform float rough, metal, flatten; uniform bool tex, rmtex, ntex, plain, two; uniform float gain;
uniform sampler2D color, rm, nmap;
const float PI=3.14159;
vec3 lin(vec3 x){ return pow(x, vec3(2.2)); }
vec3 sky(vec3 d, float r){ // a studio: a bright box above, two soft side panels, a dark floor
  float up=smoothstep(-0.25-r,0.35+r,d.y); vec3 b=mix(vec3(0.10,0.095,0.09),vec3(0.42,0.44,0.48),up);
  float k=mix(60.0,3.0,r);
  b+=vec3(2.6,2.5,2.3)*exp(k*(dot(d,normalize(vec3(0.6,0.75,0.55)))-1.0))*mix(1.0,0.35,r);
  b+=vec3(1.1,1.3,1.6)*exp(k*(dot(d,normalize(vec3(-0.85,0.35,0.25)))-1.0))*mix(1.0,0.35,r);
  b+=vec3(1.3,1.2,1.1)*exp(k*(dot(d,normalize(vec3(-0.2,0.5,-0.9)))-1.0))*mix(1.0,0.35,r);
  return b; }
void main(){
  vec4 base=c; if(tex){ vec4 s=texture(color,t); base=vec4(s.rgb,1.0)*vec4(c.rgb,1.0); }
  if(plain){ o=vec4(base.rgb,1); return; }
  vec3 N=normalize(n), V=eye; bool back=dot(N,V)<0.0;
  if(flatten>0.5){ N=normalize(cross(dFdx(p),dFdy(p))); if(dot(N,V)<0.0) N=-N; } else if(!gl_FrontFacing && two) N=-N;
  if(ntex){ vec3 dp1=dFdx(p), dp2=dFdy(p); vec2 d1=dFdx(t), d2=dFdy(t);
    vec3 a=cross(dp2,N), b=cross(N,dp1); vec3 T=a*d1.x+b*d2.x, B=a*d1.y+b*d2.y; float k=inversesqrt(max(max(dot(T,T),dot(B,B)),1e-20));
    vec3 m=texture(nmap,t).xyz*2.0-1.0; N=normalize(T*k*m.x+B*k*m.y+N*m.z); }
  float R=rough, M=metal, ao=1.0; if(rmtex){ vec4 q=texture(rm,t); R=q.r; M=q.g; ao=q.b; }
  R=clamp(R,0.05,1.0);
  vec3 a=lin(base.rgb); vec3 f0=mix(vec3(0.04),a,M); vec3 diff=a*(1.0-M);
  float nv=max(dot(N,V),0.02);
  vec3 L[3]=vec3[3](normalize(vec3(0.6,0.75,0.55)),normalize(vec3(-0.85,0.35,0.25)),normalize(vec3(-0.2,0.5,-0.9)));
  vec3 E[3]=vec3[3](vec3(2.6,2.5,2.35),vec3(0.55,0.62,0.75),vec3(1.0,0.95,0.9));
  vec3 s=vec3(0);
  for(int i=0;i<3;i++){ float nl=max(dot(N,L[i]),0.0); vec3 H=normalize(L[i]+V); float nh=max(dot(N,H),0.0), vh=max(dot(V,H),0.0);
    float A=R*R, D=A*A/(PI*pow(nh*nh*(A*A-1.0)+1.0,2.0)); float k=(R+1.0)*(R+1.0)/8.0; float G=1.0/((nl*(1.0-k)+k)*(nv*(1.0-k)+k)*4.0);
    vec3 F=f0+(1.0-f0)*pow(1.0-vh,5.0); s+=(diff/PI*(1.0-F)+D*G*F)*E[i]*nl; }
  vec3 F=f0+(max(vec3(1.0-R),f0)-f0)*pow(1.0-nv,5.0);
  vec2 ab=vec2(-1.04,1.04)*(min((1.0-R)*(1.0-R),exp2(-9.28*nv))*(1.0-R)+R*-0.0275+0.0425)+vec2(R*-0.572+1.04,R*0.022+-0.04);
  vec3 amb=diff*sky(N,1.0)*0.55+sky(reflect(-V,N),R)*(f0*max(ab.x,0.0)+max(ab.y,0.0))*0.8;
  vec3 x=(s+amb*ao)*gain; x=x*(2.51*x+0.03)/(x*(2.43*x+0.59)+0.14); o=vec4(pow(clamp(x,0,1),vec3(1/2.2)),1); }"""
ID_VS = "#version 430\nin vec3 at; uniform mat4 cam; void main(){ gl_Position=cam*vec4(at,1); }"
ID_FS = "#version 430\nuniform int first; out ivec2 o; void main(){ o=ivec2(first+gl_PrimitiveID, gl_FrontFacing?1:0); }"
ONE_FS = "#version 430\nuniform int first; out int o; void main(){ o=(first+gl_PrimitiveID+1)*2+(gl_FrontFacing?1:0); }"
# `back` pushes a mesh away from the camera, in the units of its depth.
PUSH_VS = "#version 430\nin vec3 at; uniform mat4 cam; uniform float back; void main(){ gl_Position=cam*vec4(at,1); gl_Position.z+=back; }"
ALL_VS = "#version 430\nvoid main(){ gl_Position=vec4(gl_VertexID==1?3:-1, gl_VertexID==2?3:-1, 0, 1); }"
NONE_FS = "#version 430\nout int o; void main(){ o=0; }"
# Counts the dots of the four pictures of `Tally`. They lie one above the other, and the cameras lie side by side. A dot of left out skin
# where the picture is empty is open when a straight way over empty dots leads to the background. The others are counted for each camera.
COUNT_CS = """#version 430
#extension GL_KHR_shader_subgroup_arithmetic : enable
layout(local_size_x=16, local_size_y=16) in;
uniform isampler2D ids; uniform int size, body_at, whole_at, push_at, near_at, words, slot, sums; uniform bool both;
layout(std430, binding=1) readonly buffer Marks { uint mark[]; };
layout(std430, binding=2) buffer Sums { uint sum[]; };
// Without a graphics card there are no subgroups, so each dot counts for itself there.
#ifdef GL_KHR_shader_subgroup_arithmetic
void add(int k, bool x){ uint n=subgroupAdd(x?1u:0u); if(subgroupElect() && n>0u) atomicAdd(sum[slot*sums+k], n); }
#else
void add(int k, bool x){ if(x) atomicAdd(sum[slot*sums+k], 1u); }
#endif
bool open(ivec2 p, ivec2 way){
  int view=p.x/size, row=p.y/size;
  for(int i=0;i<size;i++){
    p+=way;
    if(p.x<0 || p.y<0 || p.x/size!=view || p.y/size!=row) return false;
    if(texelFetch(ids,p,0).x>1) return false;
    if(texelFetch(ids,p+ivec2(0,size),0).x<2) return true;
  }
  return false; }
void main(){
  ivec2 p=ivec2(gl_GlobalInvocationID.xy)+ivec2(0,4*size*slot), q=p+ivec2(0,size);
  int a=texelFetch(ids,p,0).x, g=texelFetch(ids,q,0).x, w=texelFetch(ids,q+ivec2(0,size),0).x;
  uint m=mark[body_at+(g>>1)]; bool front=both || (g&1)==1, lost=mark[whole_at+(w>>1)]!=0u, past=lost && g<2;
  bool free=past && (open(q,ivec2(1,0)) || open(q,ivec2(-1,0)) || open(q,ivec2(0,1)) || open(q,ivec2(0,-1)));
  add(0, mark[a>>1]!=0u); add(1, (m&1u)!=0u); add(2, lost && (m&4u)!=0u && !front); add(3, (m&2u)!=0u && front); add(4, g>1);
  add(5, past);
  // An inner layer is in front, and a layer that belongs above it comes to the front when the inner layers are pushed back a little.
  int o=texelFetch(ids,q+ivec2(0,2*size),0).x; uint u=mark[push_at+(o>>1)];
  add(6, (m&8u)!=0u && front && (u&16u)!=0u && (both || (o&1)==1) && (mark[near_at+(g>>1)*words+int(u>>13)]>>((u>>8)&31u)&1u)!=0u);
  add(7+p.x/size, past && !free); }"""

VIEWS = {"front": (0, 0), "left": (90, 0), "back": (180, 0), "right": (-90, 0), "front_left": (40, 8), "back_right": (-140, 8)}


def camera(yaw: float, pitch: float, middle, wide: float, aspect: float = 1.0) -> tuple[np.ndarray, np.ndarray]:
    """A camera without perspective. Yaw 0 looks at the front, and yaw 90 at the character's left side."""
    a, b = np.radians(yaw), np.radians(pitch)
    back = np.array([np.sin(a) * np.cos(b), np.sin(b), np.cos(a) * np.cos(b)])
    right = np.array([np.cos(a), 0, -np.sin(a)])
    up = np.cross(back, right)
    m = np.eye(4)
    m[0, :3], m[1, :3], m[2, :3] = right * 2 / wide, up * 2 * aspect / wide, -back / 4
    m[:3, 3] = -m[:3, :3] @ np.asarray(middle, float)
    return m, back


def normals(v, f):
    n = np.cross(v[f[:, 1]] - v[f[:, 0]], v[f[:, 2]] - v[f[:, 0]])
    out = np.stack([np.bincount(f.ravel(), np.repeat(n[:, k], 3), len(v)) for k in range(3)], 1)
    return out / np.maximum(np.linalg.norm(out, axis=1, keepdims=True), 1e-12)


class Mesh:
    """What `Renderer.look` draws. `colour` is one colour, or one for each point."""

    def __init__(self, v, f, n=None, uv=None, colour=(0.7, 0.7, 0.7), rough=0.6, metal=0.0, texture=None, rm=None, normal=None, plain=False, two=False, flat=False):
        self.v, self.f = np.asarray(v, "f4"), np.asarray(f, "i4")
        self.n = np.asarray(normals(np.asarray(v, float), self.f) if n is None else n, "f4")
        self.uv = np.zeros((len(self.v), 2), "f4") if uv is None else np.asarray(uv, "f4")
        c = np.asarray(colour, "f4")
        self.c = np.c_[np.broadcast_to(c[..., :3], (len(self.v), 3)), np.ones(len(self.v))].astype("f4")
        self.rough, self.metal, self.texture, self.rm, self.normal, self.plain, self.two, self.flat = rough, metal, texture, rm, normal, plain, two, flat


class Renderer:
    def __init__(self) -> None:
        # A Colab machine has no screen, but its graphics card also draws without one.
        self.g = moderngl.create_standalone_context(require=430, **({"backend": "egl"} if sys.platform == "linux" else {}))
        self.p, self.ip = self.g.program(VS, FS), self.g.program(ID_VS, ID_FS)
        self.pics, self.numbered = {}, {}

    def _picture(self, t):
        key = id(t)
        if key not in self.pics:
            a = np.asarray(t)
            a = (np.clip(a, 0, 1) * 255 + 0.5).astype("u1") if a.dtype.kind == "f" else a
            q = self.g.texture((a.shape[1], a.shape[0]), a.shape[2], a[::-1].tobytes(), alignment=1)
            q.build_mipmaps()
            q.filter, q.anisotropy = (moderngl.LINEAR_MIPMAP_LINEAR, moderngl.LINEAR), 8.0
            self.pics[key] = q, t
        return self.pics[key][0]

    def look(self, meshes, yaw=0.0, pitch=0.0, middle=(0, 0.8, 0), wide=1.75, size=(900, 900), ground=(0.42, 0.425, 0.44), gain=1.0) -> np.ndarray:
        """A picture with its rows from top to bottom. Texture places count from the bottom."""
        g, (w, h) = self.g, size
        cam, eye = camera(yaw, pitch, middle, wide, w / h)
        ms = g.framebuffer([g.renderbuffer((w, h), 4, samples=min(8, g.max_samples))], g.depth_renderbuffer((w, h), samples=min(8, g.max_samples)))
        ms.use()
        ms.clear(*ground, 1.0)
        g.enable(moderngl.DEPTH_TEST)
        g.disable(moderngl.CULL_FACE)
        p = self.p
        p["cam"].write(cam.T.astype("f4").tobytes())
        for m in meshes:
            for k, x in (("eye", tuple(eye)), ("rough", m.rough), ("metal", m.metal), ("flatten", float(m.flat)), ("plain", m.plain), ("two", m.two), ("gain", gain),
                         ("tex", m.texture is not None), ("rmtex", m.rm is not None), ("ntex", m.normal is not None)):
                if k in p:
                    p[k].value = x
            for k, (name, t) in enumerate((("color", m.texture), ("rm", m.rm), ("nmap", m.normal))):
                p[name].value = k
                if t is not None:
                    self._picture(t).use(k)
            b = [g.buffer(x.tobytes()) for x in (m.v, m.n, m.uv, m.c, m.f)]
            a = g.vertex_array(p, [(b[0], "3f", "at"), (b[1], "3f", "nor"), (b[2], "2f", "uv"), (b[3], "4f", "col")], b[4])
            a.render()
            for x in (a, *b):
                x.release()
        out = g.framebuffer([g.texture((w, h), 4)])
        g.copy_framebuffer(out, ms)
        a = np.frombuffer(out.read(components=3), "u1").reshape(h, w, 3)[::-1].copy()
        for x in (*out.color_attachments, out, *ms.color_attachments, ms.depth_attachment, ms):
            x.release()
        return a

    def numbers(self, meshes, cams, size=512):
        """For each camera, the number of the triangle in front (from 0, over all meshes, -1 for none) and whether its front is seen.

        `meshes` is a list of (points, triangles). The triangles are counted on from one mesh to the next.
        """
        g = self.g
        # All cameras draw into one large picture, side by side, because each reading from the graphics card costs a wait.
        side = max(1, min(int(np.ceil(np.sqrt(len(cams)))), 4096 // size))
        whole = (side * size,) * 2
        if getattr(self, "_whole", None) != whole:
            self._fb = g.framebuffer([g.texture(whole, 2, dtype="i4")], g.depth_renderbuffer(whole))
            self._whole, self._empty = whole, np.full((*whole, 2), -1, "i4").tobytes()
        self._fb.use()
        g.enable(moderngl.DEPTH_TEST)
        g.disable(moderngl.CULL_FACE)
        vaos, first = [], 0
        for v, f in meshes:
            b = g.buffer(np.asarray(v, "f4").tobytes()), g.buffer(np.asarray(f, "i4").tobytes())
            vaos.append((g.vertex_array(self.ip, [(b[0], "3f", "at")], b[1]), b, first))
            first += len(f)
        out = np.empty((len(cams), size, size, 2), "i4")
        for i in range(0, len(cams), side * side):
            some = cams[i : i + side * side]
            self._fb.viewport = (0, 0, *whole)
            self._fb.clear()
            self._fb.color_attachments[0].write(self._empty)
            for k, cam in enumerate(some):
                self._fb.viewport = (k % side * size, k // side * size, size, size)
                self.ip["cam"].write(cam.T.astype("f4").tobytes())
                for a, _, start in vaos:
                    self.ip["first"].value = start
                    a.render()
            got = np.frombuffer(self._fb.read(viewport=(0, 0, *whole), components=2, dtype="i4"), "i4").reshape(*whole, 2)
            for k in range(len(some)):
                y, x = k // side * size, k % side * size
                out[i + k] = got[y : y + size, x : x + size]
        for a, b, _ in vaos:
            for x in (a, *b):
                x.release()
        return out[..., 0], out[..., 1].astype(bool)


class Tally:
    """Counts what several cameras see of a garment on a body. The graphics card draws and counts, and only the sums come back.

    There are four pictures for each camera: the body alone, the garment with the skin that the game draws, the garment with all of the
    skin, and the garment with its inner layers pushed back by `PUSH` metres. `layers` holds the inner triangles, the triangles that may
    lie above them, the part of each triangle, and which parts lie close above each triangle. `cover`, `gone` and `under` tell for each triangle of the body or of the garment whether it counts as covered
    skin, whether the game leaves it out, and whether it belongs below a plate. `both` counts back sides as front sides.

    Up to `BATCH` poses go to the graphics card at once, because each answer from it costs a wait.
    """

    BATCH = 8
    PUSH = 0.015

    def __init__(self, r: Renderer, f, skin_f, cover, gone, under, views: int, size: int, both: bool, layers) -> None:
        g = self.g = r.g
        self.size, self.views, self.whole = size, views, (views * size, 4 * size * self.BATCH)
        self.p, self.none, self.count = g.program(PUSH_VS, ONE_FS), g.vertex_array(g.program(ALL_VS, NONE_FS), []), g.compute_shader(COUNT_CS)
        if self.whole not in r.numbered:
            ids = g.texture(self.whole, 1, dtype="i4")
            ids.filter = moderngl.NEAREST, moderngl.NEAREST
            r.numbered[self.whole] = ids, g.framebuffer([ids], g.depth_renderbuffer(self.whole))
        self.ids, self.fb = r.numbered[self.whole]
        n, drawn = len(f), np.nonzero(~gone)[0]
        # The first entry of each list stands for dots that show nothing.
        body = np.r_[0, cover]
        inner, outer, part, near = layers
        kind = 4 + 2 * under.astype(int) + 8 * inner + 16 * outer + 256 * part.astype(int)
        game = np.r_[0, kind, cover[drawn]]
        order = np.r_[np.nonzero(~inner)[0], np.nonzero(inner)[0]]
        self.still, self.inner = int((~inner).sum()), bool(inner.any())
        self.lost = np.r_[0, np.zeros(n, int), gone].astype(bool)
        # The parts above each triangle, as bits.
        words = (near.shape[1] + 31) // 32
        bits = np.zeros((n + 1, words), "u4")
        for k in range(near.shape[1]):
            bits[1:, k // 32] |= near[:, k].astype("u4") << np.uint32(k % 32)
        self.marks = g.buffer(np.concatenate([body, game, self.lost, [0], kind[order], bits.ravel()]).astype("u4").tobytes())
        for k, x in (("size", size), ("body_at", len(body)), ("whole_at", len(body) + len(game)), ("push_at", len(body) + len(game) + len(self.lost)),
                     ("near_at", len(body) + len(game) + len(self.lost) + 1 + n), ("words", words), ("both", both), ("ids", 0), ("sums", 7 + views)):
            self.count[k].value = x
        self.sums = g.buffer(reserve=4 * (7 + views) * self.BATCH)
        # Each pose of a batch has its own points.
        lists = [g.buffer(np.ascontiguousarray(t, "i4").tobytes()) for t in (f, skin_f, skin_f[drawn], f[order[: self.still]], f[order[self.still :]] if self.inner else f[:1])]
        self.points, self.pictures = [], []
        for _ in range(self.BATCH):
            x, y = (g.buffer(reserve=12 * (int(t.max()) + 1), dynamic=True) for t in (f, skin_f))
            coat, skin, less, upper, lower = (g.vertex_array(self.p, [(v, "3f", "at")], t) for v, t in zip((x, y, y, x, x), lists))
            self.points.append((x, y))
            self.pictures.append(([(skin, 0, 0)], [(coat, 0, 0), (less, n, 0)], [(coat, 0, 0), (skin, n, 0)], [(upper, 0, 0), (lower, self.still, self.PUSH / 4)] if self.inner else []))

    def __call__(self, poses: list) -> list[list[int]]:
        """The numbers of dots for each pose, which is the points of the garment, those of the body, and the cameras: covered skin of the
        body alone, covered skin that shows, holes, things from below a plate, everything that is drawn, skin that is left out and
        sticks out past the outline, and inner layers that come through an outer layer."""
        out = []
        for i in range(0, len(poses), self.BATCH):
            out += self._some(poses[i : i + self.BATCH])
        return out

    def _some(self, poses: list) -> list:
        import cv2

        g, s = self.g, self.size
        self.fb.use()
        self.fb.viewport = (0, 0, self.whole[0], 4 * s * len(poses))
        self.fb.clear()
        g.disable(moderngl.CULL_FACE)
        g.disable(moderngl.DEPTH_TEST)          # numbers cannot be cleared, so a triangle over everything writes 0
        self.none.render(moderngl.TRIANGLES, vertices=3)
        g.enable(moderngl.DEPTH_TEST)
        self.sums.write(np.zeros(self.sums.size // 4, "u4").tobytes())
        for slot, (x, body, cams) in enumerate(poses):
            for b, v in zip(self.points[slot], (x, body)):
                b.write(np.ascontiguousarray(v[: b.size // 12], "f4").tobytes())
            for k, cam in enumerate(cams):
                self.p["cam"].write(cam.T.astype("f4").tobytes())
                for row, meshes in enumerate(self.pictures[slot]):
                    self.fb.viewport = (k * s, (4 * slot + row) * s, s, s)
                    for a, first, back in meshes:
                        self.p["first"].value, self.p["back"].value = first, back
                        a.render()
        self.marks.bind_to_storage_buffer(1)
        self.sums.bind_to_storage_buffer(2)
        self.ids.use(0)
        g.memory_barrier()
        for slot in range(len(poses)):
            self.count["slot"].value = slot
            self.count.run(self.views * s // 16, s // 16)
        g.memory_barrier()
        out = []
        for slot, n in enumerate(np.frombuffer(self.sums.read(), "u4").astype(int).reshape(self.BATCH, -1)[: len(poses)]):
            base, skin, hole, under, drawn, past, through = n[:7]
            for k in np.nonzero(n[7:])[0]:
                # Where the picture is empty, skin that is left out either sticks out past the outline of the garment, which nobody
                # can see, or the camera looks right through the garment. In the second case garment lies all around the empty place.
                game, full = np.frombuffer(self.fb.read(viewport=(k * s, (4 * slot + 1) * s, s, 2 * s), components=1, dtype="i4"), "i4").reshape(2, s, s) >> 1
                empty = game == 0
                count, who = cv2.connectedComponents(empty.astype("u1"), connectivity=4)
                open_ = np.zeros(count, bool)
                open_[who[empty & (full == 0)]] = True
                closed = int((self.lost[full] & empty & ~open_[who]).sum())
                hole, past = hole + closed, past - closed
            out.append([int(q) for q in (base, skin, hole, under, drawn, past, through)])
        return out


_one = None


def renderer() -> Renderer:
    global _one
    if _one is None:
        _one = Renderer()
    return _one


def sheet(rows, path, gap: int = 4) -> None:
    """Puts pictures of the same height into rows and saves them."""
    rows = [np.concatenate([np.pad(x, ((0, 0), (0, gap), (0, 0)), constant_values=30) for x in r], 1) for r in rows]
    wide = max(r.shape[1] for r in rows)
    rows = [np.pad(r, ((0, gap), (0, wide - r.shape[1]), (0, 0)), constant_values=30) for r in rows]
    Image.fromarray(np.concatenate(rows, 0)).save(path)
