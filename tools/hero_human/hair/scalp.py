"""Paint a feathered scalp under the fitted hair in the head's own UV layout."""
import cv2
import numpy as np
from PIL import Image

from mesh import c, ROOT


def places(hair, size):
    """The point of the head that each texel of the head's picture shows. Texels outside the hair's part of the head stay at zero."""
    d = hair.face
    pos = np.zeros((size,size,3), np.float32)
    tex = (d['uv']*[1,-1]+[0,1])*size-.5
    for f in d['f']:
        q = d['v'][f]
        if q[:,1].max() < -104 or q[:,2].min() > 127:
            continue
        uv = tex[f]
        x0,y0 = np.maximum(0,np.ceil(uv.min(0))).astype(int)
        x1,y1 = np.minimum(size,np.ceil(uv.max(0))).astype(int)
        if x1<=x0 or y1<=y0:
            continue
        a,b = uv[1:]-uv[0]
        area = a[0]*b[1]-b[0]*a[1]
        if abs(area)<1e-10:
            continue
        y,x = np.ogrid[y0:y1,x0:x1]
        x,y = x-uv[0,0],y-uv[0,1]
        u,v = (x*b[1]-y*b[0])/area,(a[0]*y-a[1]*x)/area
        inside = (u>=-1e-4)&(v>=-1e-4)&(u+v<=1.0001)
        pos[y0:y1,x0:x1][inside] = q[0]+u[inside,None]*(q[1]-q[0])+v[inside,None]*(q[2]-q[0])
    return pos


def paint(hair):
    size = 2048
    pos = places(hair, size)
    x,y,z = pos.transpose(2,0,1)
    angle = np.degrees(np.arctan2(x,z-20))
    az = np.abs(angle)
    hairline = np.interp(angle,[-180,-130,-112,-104,-97,-85,-75,-69,-63,-56,-49,
                                -42,-34,-22,-9,4,18,24,32,41,49,56,63,69,75,85,
                                97,104,112,130,180],
                             [-81,-56,-34,-8,3,7,9,13,16,25,36,43,47,51,55,58,
                              60,60,55,44,33,23,17,14,9,7,3,-8,-34,-56,-81])
    if hair.gender == 'male':
        hairline = np.interp(az,[0,8,18,24,32,41,48,53,60,67,75,82,92,102,112,128,150,180],
                             [56,58,61,61,55,43,33,27,17,5,0,3,4,-3,-33,-62,-79,-81])
    dist = y-hairline+.9*np.sin(angle*.38)+.4*np.sin(angle*1.7)
    noise = np.random.default_rng(42).standard_normal(x.shape).astype('float32')
    dist += 1.4*cv2.GaussianBlur(noise,(7,7),1)+.32*noise
    if hair.name in ('ponytail_female','braid_female'):
        dist -= c.smoothstep(56,15,az)*1.8
    if hair.name == 'short_male':
        dist -= c.smoothstep(44,100,az)*9
        mask = c.smoothstep(-4,11+14*c.smoothstep(42,98,az),dist)
    elif hair.name == 'carth':
        mask = c.smoothstep(-4,11,dist)
    else:
        mask = c.smoothstep(-4,5,dist)
    mask[(np.sum(pos*pos, axis=-1)<40**2)|((az>70)&(az<110)&(abs(x)>79)&(y<3))] = 0
    # Extend painted pixels beyond the UV seams for filtering.
    invalid = np.sum(pos*pos, axis=-1)<40**2
    border = invalid & (cv2.dilate(mask,np.ones((13,13),np.uint8))>0)
    mask[border] = cv2.dilate(mask,np.ones((13,13),np.uint8))[border]
    dist[border] = cv2.dilate(dist,np.ones((13,13),np.uint8))[border]
    Image.fromarray(np.round(mask*255).astype('uint8')).save(ROOT/hair.name/'scalp_hair.png')
    return dist


def grow(hair, lines, sheet, rng, count=9000, dense=(2.5, 12.0), short=(4.0, 9.0), before=2.5, strength=(0.25, 0.75), size=4096, lowest=None, curl=0., partings=(), fine=()):
    """Paints the skin under the hair: single short hairs along the hairline that grow the way the hair does, and dark skin behind them.

    `lines` are the `layers.Hairline`s of the style, and `sheet` is the hair's surface, or a list of surfaces. The hairs stand thinly in front of a line and close together behind it.
    `lowest` gives the lowest height at which hair grows, for places from the back of the head to the front. It is for long hair that hangs over the face and the neck.
    `partings` are the lines among `lines` that are partings. Hair grows on both sides of a parting, so the skin is as dark there as under the rest of the hair,
    with only a thin lighter line in its middle.
    `fine` adds the finest hairs in front of a line, as tuples of the line, the greatest distance in millimetres, the number of hairs, their strength, and how far
    they turn away from the way of the hair, in degrees. They are close together at the line and thin out with the distance.
    """
    from scipy.spatial import cKDTree

    spots = np.concatenate([np.stack([np.interp(np.linspace(0, len(l.p)-1, 2400), np.arange(len(l.p)), q) for q in l.p.T], 1) for l in lines])
    ways = np.concatenate([np.stack([np.interp(np.linspace(0, len(l.p)-1, 2400), np.arange(len(l.p)), q) for q in l.way.T], 1) for l in lines])
    ways /= np.maximum(np.linalg.norm(ways, axis=1, keepdims=True), 1e-9)
    normal = np.concatenate([np.stack([np.interp(np.linspace(0, len(l.p)-1, 2400), np.arange(len(l.p)), q) for q in l.n.T], 1) for l in lines])
    into = np.concatenate([np.stack([np.interp(np.linspace(0, len(l.p)-1, 2400), np.arange(len(l.p)), q) for q in l.into.T], 1) for l in lines])
    into /= np.maximum(np.linalg.norm(into, axis=1, keepdims=True), 1e-9)
    # The dark skin is smooth, so a quarter of the size is enough for it.
    half = size//4
    pos = places(hair, half)
    x, y, z = pos.transpose(2, 0, 1)
    known = np.sum(pos*pos, axis=-1) > 40**2
    inside = np.full((half, half), -99., np.float32)
    # The edge of the hair is where the hair ends. A parting is no such edge.
    ends = np.repeat([not any(l is q for q in partings) for l in lines], 2400)
    dist, _ = cKDTree(spots[ends]).query(pos[known], workers=4)
    # A place lies under the hair when the nearest place of the hair's surface is not on its edge.
    sheets = sheet if isinstance(sheet, list) else [sheet]
    under, edge = [], []
    for s in sheets:
        rows = len(s.p)
        a, t = np.meshgrid(np.linspace(0, rows-1, 180), np.linspace(0, 1, 180), indexing='ij')
        _, at, _ = hair.closest(s.at(a*s.step+s.first, t))
        # Two edges that meet at the nape are no edges.
        closed = np.linalg.norm(s.p[0]-s.p[-1], axis=1).max() < 3
        out = (t < .002) | ((t > .998) & (not closed)) | (((a < .01) | (a > rows-1.01)) & (not closed))
        # Hair that hangs free behind the neck does not grow there.
        near = at[..., 1] > (spots[:, 1].min()-2 if len(sheets) > 1 else -np.inf)
        under.append(at[near])
        edge.append(out[near])
    under, edge = np.concatenate(under), np.concatenate(edge)
    # Only the edges on the given lines are hairlines. The crown and the tips are not, nor is an edge where two surfaces meet.
    if lowest or len(sheets) > 1:
        edge &= cKDTree(spots[ends]).query(under, workers=4)[0] < 5
    if partings:
        edge &= cKDTree(spots[~ends]).query(under, workers=4)[0] > 4
    away, near = cKDTree(under).query(pos[known], workers=4)
    # The dark skin ends a few millimetres outside the hair, also where no hairline is near, such as under a hair tie.
    inside[known] = np.minimum(np.where(edge[near], -1, 1)*np.minimum(dist, 25), (6-away)*3)
    # Skin on the far side of the hairline is bare, also where hair hangs close over it. Where the line meets a parting, the hair of its last places
    # goes sideways and says nothing about the way up, so the places beside them decide.
    clean = ends.copy()
    if partings:
        clean[ends] = cKDTree(spots[~ends]).query(spots[ends], workers=4)[0] > 9
    _, nearest = cKDTree(spots[clean]).query(pos[known], workers=4)
    past = np.sum((pos[known]-spots[clean][nearest])*into[clean][nearest], axis=1)
    inside[known] = np.where((past < 0) & (dist < 30), np.minimum(inside[known], past), inside[known])
    if lowest:
        inside = np.where(y < np.interp(z, *lowest), np.minimum(inside, y-np.interp(z, *lowest)), inside)
    noise = rng.standard_normal((half, half)).astype('float32')
    noise = cv2.GaussianBlur(noise, (0, 0), 1.1)*2.2
    mask = c.smoothstep(dense[0], dense[1], inside+1.3*noise)*.92
    if partings:
        gap, _ = cKDTree(spots[~ends]).query(pos[known], workers=4)
        mask[known] *= 1-.55*np.exp(-(gap/(.75+.25*noise[known]))**2)
    ear = (np.abs(x) > 78.5) & (y < 2) & (z > -14) & (z < 34)
    mask[ear | ~known] = 0
    mask = cv2.resize(mask.astype('float32'), (size, size), interpolation=cv2.INTER_LINEAR)
    # Each hair is a short curve on the skin, drawn in the picture's own layout.
    step = np.r_[0, np.cumsum(np.linalg.norm(np.diff(spots, axis=0), axis=1))]
    pick = rng.integers(0, len(spots), count)
    share = rng.random(count)
    d = -before+(dense[1]+4+before)*np.sqrt(share)
    way, n = ways[pick], normal[pick]
    side = np.cross(way, n)
    p0 = spots[pick]+into[pick]*d[:, None]+side*rng.normal(0, 1.2, count)[:, None]
    turn = rng.normal(0, .24, count)+.12*np.sin(pick*.021)
    bend = rng.normal(0, .3+curl, count)
    long = rng.uniform(*short, count)*c.smoothstep(-before-3, 3, d)
    k = np.linspace(0, 1, 7)
    pts = []
    for q in k:
        angle = turn+bend*q
        pts.append(p0+(way*np.cos(angle)[:, None]+side*np.sin(angle)[:, None])*(long*q)[:, None])
    pts = np.stack(pts, 1)
    level = rng.uniform(*strength, count)*c.smoothstep(-before-2, 4, d)
    for line, front, number, strong, spread in fine:
        q = np.sort(rng.uniform(0, len(line.p)-1, number))
        read = lambda v: np.stack([np.interp(q, np.arange(len(v)), x) for x in v.T], 1)
        w0, n0 = read(line.way), read(line.n)
        w0 /= np.maximum(np.linalg.norm(w0, axis=1, keepdims=True), 1e-9)
        # The distance changes along the line, so that the hairs stand in loose groups.
        reach_ = front*(.62+.38*np.sin(q*.31+1.1)*np.sin(q*.083+.4))
        ahead_ = reach_*rng.random(number)**2.
        root = read(line.p)-read(line.into)*ahead_[:, None]
        a0, a1 = np.radians(rng.normal(0, spread, number)), rng.normal(0, .35, number)
        size_ = rng.uniform(6, 15, number)*(1-.45*ahead_/front)
        s0 = np.cross(w0, n0)
        more = np.stack([root+(w0*np.cos(a0+a1*q_)[:, None]+s0*np.sin(a0+a1*q_)[:, None])*(size_*q_)[:, None] for q_ in k], 1)
        pts = np.concatenate([pts, more])
        level = np.concatenate([level, strong*rng.uniform(.45, 1, number)*(1-.65*ahead_/front)])
    count = len(pts)
    _, tri, bary = hair.skin.closest(pts.reshape(-1, 3))
    uv = (hair.face['uv'][hair.face['f'][tri]]*bary[..., None]).sum(1).reshape(count, len(k), 2)
    uv = (uv*[1, -1]+[0, 1])*size-.5
    whole = np.linalg.norm(np.diff(uv, axis=1), axis=2).max(1) < 60
    lines_ = np.zeros((size, size), np.uint8)
    for i in np.argsort(level):
        if not whole[i]:
            continue
        q = np.round(uv[i]*16).astype(np.int32)
        for j in range(len(k)-1):
            fade = 1-.75*(j/(len(k)-2))**2
            cv2.line(lines_, tuple(q[j]), tuple(q[j+1]), int(255*level[i]*fade), 1, cv2.LINE_AA, 4)
    mask = 1-(1-mask)*(1-lines_.astype('float32')/255)
    Image.fromarray(np.round(np.clip(mask, 0, 1)*255).astype('uint8')).save(ROOT/hair.name/'scalp_hair.png', compress_level=2)
