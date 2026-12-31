"""Shape MakeHuman's Afro to the head, with a soft hairline and small tufts of curls.

The outer shape, the closed layer and the curl cards come from MakeHuman's mesh. The closed layer comes down to the skin at the hairline.
Around the original cards lie more tufts, short curls at the hairline, and loose hairs at the outline. All lengths are in millimetres.
"""
import numpy as np
from scipy.ndimage import gaussian_filter
from scipy.spatial import cKDTree

import curls
import layers
import scalp
from mesh import Hair, Obj, ROOT, c, load_head, simplify, subdivide, tris, unit

# The middle of the head. All hair stands away from it.
MIDDLE = np.array([0., 21., 14.])
# The height of the hairline for angles around the head, from the back over the left side to the front.
LINE = dict(female=[(-180,-84),(-150,-82),(-134,-66),(-122,-36),(-112,-6),(-104,1),(-97,1),(-86,1),(-79,-3),(-72,-9),(-66,-3),(-61,8),(-55,22),(-49,34),(-42,44),(-34,49),(-22,53),(-9,57),(0,58)],
            male=[(-180,-82),(-150,-80),(-134,-66),(-122,-38),(-113,-10),(-104,-2),(-97,-2),(-88,-2),(-80,-7),(-73,-16),(-67,-10),(-62,6),(-56,21),(-50,34),(-44,43),(-36,51),(-26,58),(-16,60),(-8,58),(0,57)])
ROWS = 18


def fit(v, female):
    """Moves MakeHuman's mesh over the base head."""
    x,y,z = v.T
    arc = c.smoothstep(731,848,y)
    side = c.smoothstep(67,94,abs(x))
    x = x*(1.04 if female else 1.01)
    h = y-729-(6 if female else 10)*arc
    z = z-25-3*c.smoothstep(99,145,z)+2*side-7*c.smoothstep(-1,-55,z)
    return np.stack([x,h,z+(0 if female else 6)],1)


def on_skin(hair, start, way):
    """The outermost places of the skin on lines that start at `start` and run along `way`."""
    p = start+way*170
    for _ in range(45):
        d = hair.closest(p)[0]
        p = p-way*np.maximum(d,0)[:,None]*.96
    return p


def crown(hair, cap, rng):
    """The surface of the hair as one sheet. Its rows run from the hairline to the top of the head."""
    step,m = .5,64
    a = np.arange(-ROWS,ROWS+step/2,step)
    angle = a*10
    line = LINE[hair.gender]
    high = np.interp(-abs(angle),*np.array(line).T)
    uneven = layers.blend(len(a),22,rng,1.1)+1.6*np.sin(angle*.31)*c.smoothstep(150,90,abs(angle))
    high += uneven*c.smoothstep(180,165,abs(angle))
    way = np.stack([np.sin(np.radians(angle)),0*a,np.cos(np.radians(angle))],1)
    first = on_skin(hair,np.stack([0*a,high,20+0*a],1),way)
    from_middle = unit(first-MIDDLE)
    top = unit(np.array([0,1.,-.12]))
    t = np.linspace(0,1,m)
    # Each row turns from the hairline to the top at an even speed.
    whole = np.arccos(np.clip(from_middle@top,-1,1))[:,None]
    k = t[None]
    way = (np.sin((1-k)*whole)[...,None]*from_middle[:,None]+np.sin(k*whole)[...,None]*top)/np.sin(whole)[...,None]
    way = unit(way)
    skin = on_skin(hair,np.broadcast_to(MIDDLE,way.shape).reshape(-1,3),way.reshape(-1,3)).reshape(way.shape)
    near = np.linalg.norm(skin-MIDDLE,axis=-1)
    d,i = cKDTree(unit(cap-MIDDLE)).query(way.reshape(-1,3),k=8,workers=4)
    w = 1/np.maximum(d,.01)**2
    far = ((np.linalg.norm(cap-MIDDLE,axis=1)[i]*w).sum(1)/w.sum(1)).reshape(near.shape)
    along = np.concatenate([np.zeros((len(a),1)),np.cumsum(np.linalg.norm(np.diff(skin,axis=1),axis=-1),axis=1)],1)
    # The hair is short at the hairline and reaches its full height 4 cm behind it.
    wide = np.interp(abs(angle),[0,50,75,110,180],[42,34,36,30,50])[:,None]
    rise = np.maximum(1-(1-np.clip(along/wide,0,1))**2,0)**.85
    full = np.maximum(far-near,14)
    full = gaussian_filter(np.concatenate([full]*3),(2.,2.),mode='nearest')[len(a):2*len(a)]
    # Slow bumps, so that the outline is no perfect ball.
    q = way*3.1
    bump = np.sin(q[...,0]*2.3+1.1*np.sin(q[...,1]*1.9)+.4)*np.sin(q[...,1]*2.7+q[...,2])+.6*np.sin(q[...,2]*4.1+q[...,0]*3.3+1.7)
    tall = np.maximum(.7+full*(1+.055*bump)*rise,.7)
    grid = skin+way*tall[...,None]
    grid[-1] = grid[0]
    return layers.Sheet(grid,-ROWS,lambda g: g-MIDDLE,step),along,tall,a,t


class Cover:
    """Finds the place of the sheet for any point, and even random places on it."""

    def __init__(self, s, along, tall, a, t):
        self.s = s
        self.a,self.t = (q.ravel() for q in np.meshgrid(np.linspace(-ROWS,ROWS,433),np.linspace(0,1,190),indexing='ij'))
        self.p,self.n = s.at(self.a,self.t),s.normal(self.a,self.t)
        self.edge = s._read(along,self.a,self.t)[:,0]
        self.high = s._read(tall,self.a,self.t)[:,0]
        grid = self.p.reshape(433,190,3)
        area = np.linalg.norm(np.cross(np.gradient(grid,axis=0),np.gradient(grid,axis=1)),axis=-1).ravel()
        self.area = area
        self.tree = cKDTree(unit(self.p-MIDDLE))

    def nearest(self, p):
        return self.tree.query(unit(p-MIDDLE),workers=4)[1]

    def spread(self, count, rng, where):
        """`count` places at even distances from one another. `where` gives the share of places for each distance from the hairline."""
        share = self.area*where(self.edge)
        some = rng.choice(len(share),min(count*14,60000),p=share/share.sum())
        spots = self.p[some]+rng.normal(0,.6,(len(some),3))
        middle = spots[:count].copy()
        for _ in range(5):
            _,i = cKDTree(middle).query(spots,workers=4)
            number = np.bincount(i,minlength=count)
            for j in range(3):
                middle[:,j] = np.where(number>0,np.bincount(i,spots[:,j],minlength=count)/np.maximum(number,1),middle[:,j])
        return self.nearest(middle)


class Cards:
    """Collects the cards and remembers which vertices belong to which card."""

    def __init__(self, hair):
        self.hair,self.rows = hair,[]

    def add(self, root, grow, side, light, long, width, names, *, bend=0., part=0, along=2, flip=None, round_=.55):
        """One card for each root. `grow` is its direction, `side` the direction of its width and `light` the normal for the light."""
        k = np.linspace(0,1,along+1)
        face = unit(np.cross(side,grow))
        path = root[:,None]+grow[:,None]*(long[:,None]*k)[...,None]+face[:,None]*(np.asarray(bend)*long)[:,None,None]*(k**2)[None,:,None]
        u = np.array([-.5,.5])
        p = path[:,None]+side[:,None,None]*(u[None]*width[:,None])[...,None,None]
        n = len(root)
        flip = np.zeros(n,bool) if flip is None else flip
        uv = np.empty((n,2,along+1,2))
        for name in set(names):
            i = np.flatnonzero(names==name)
            one = np.where(flip[i][:,None],1-np.array([0,1.]),np.array([0,1.]))
            uv[i] = curls.place(name,one[:,:,None],k[None,None])
        start = sum(len(q['v']) for q in self.hair.items)
        one = layers.quads(np.arange(2*(along+1)).reshape(2,along+1))
        f = tris((one[None]+(np.arange(n)*2*(along+1))[:,None,None]).reshape(-1,4))
        # The light goes around each card as if it were a round curl.
        light = light[:,None,None]+side[:,None,None]*(u*2*round_)[None,:,None,None]
        light = np.broadcast_to(light,p.shape)
        self.hair.items.append(dict(v=p.reshape(-1,3),uv=uv.reshape(-1,2),n=unit(light.reshape(-1,3)),part=np.full(len(f),part,np.uint8),f=f,
                                    depth=np.broadcast_to(.35+.6*k,p.shape[:3]).ravel().copy(),strand=np.broadcast_to(k,p.shape[:3]).ravel().copy(),swing=np.zeros(n*2*(along+1)),cards=n))
        self.rows.append((start,n,along+1,part))


def pick(rng, kind, number, count):
    return np.array([f'{kind}{j}' for j in rng.integers(0,number,count)])


def core(hair, obj, cover, female, rng):
    """MakeHuman's closed layer. It lies under the tufts and ends on the skin inside the hairline."""
    faces,tex = obj.cut(1)
    keys,idx = np.unique(faces.ravel(),return_inverse=True)
    p,q = obj.v[keys],idx.reshape(-1,4)
    for _ in range(2):
        p,_,q = subdivide(p,np.zeros((len(p),2)),q)
    i = cover.nearest(fit(p,female))
    d,j = cover.tree.query(unit(fit(p,female)-MIDDLE),k=5,workers=4)
    w = 1/np.maximum(d,.002)**2
    w /= w.sum(1,keepdims=True)
    read = lambda x: (x[j]*(w[...,None] if x.ndim==2 else w)).sum(1)  # noqa: E731
    high,normal,edge = read(cover.high),unit(read(cover.n)),cover.edge[i]
    v = read(cover.p)-normal*np.minimum(.5+.34*high,np.maximum(high-.7,0))[:,None]
    f = tris(q)
    f = f[(edge[f].min(1)>9.)]
    a,b,d = v[f].transpose(1,0,2)
    f = f[np.linalg.norm(np.cross(b-a,d-a),axis=1)>.05]
    # The picture is laid on in patches of about 5 cm, each from another part of the sheet and at its true size.
    middle = v[f].mean(1)
    seeds = middle[rng.choice(len(middle),46,replace=False)]
    for _ in range(6):
        patch = cKDTree(seeds).query(middle)[1]
        seeds = np.array([middle[patch==k].mean(0) if (patch==k).any() else seeds[k] for k in range(len(seeds))])
    lo,_,y0,y1,*_ = curls.CARDS['carpet']
    x1 = curls.CARDS['carpet'][1]
    out_v,out_f,out_uv,out_n,out_t = [],[],[],[],[]
    count = 0
    for k in range(len(seeds)):
        ff = f[patch==k]
        if not len(ff):
            continue
        ids,new = np.unique(ff,return_inverse=True)
        n = unit(normal[ids].mean(0))
        x = unit(np.cross(n,rng.normal(size=3)))
        y = np.cross(n,x)
        uv = np.stack([(v[ids]-seeds[k])@x,(v[ids]-seeds[k])@y],1)*16
        size = np.ptp(uv,axis=0)
        room = np.array([x1-lo-16,y1-y0-16])-size
        uv = uv-uv.min(0)+[lo+8,y0+8]+rng.random(2)*np.maximum(room,0)
        out_v.append(v[ids]); out_n.append(normal[ids]); out_uv.append(uv/curls.SIZE); out_f.append(new.reshape(-1,3)+count)
        out_t.append(np.clip(high[ids]/30,0,1))
        count += len(ids)
    hair.add(np.concatenate(out_v),np.concatenate(out_f),np.concatenate(out_uv),np.concatenate(out_n),.29,np.concatenate(out_t))


def original(obj, female):
    """MakeHuman's curl cards, each cut into three. Gives the middle of the root, the direction and the length."""
    keep = ~np.isin(obj.f[:,0],obj.parts[0]+obj.parts[1])
    p = np.stack([fit(q,female) for q in obj.v[obj.f[keep]].transpose(1,0,2)],1)
    high = obj.tex[obj.t[keep]][...,1]
    order = np.argsort(high,axis=1,kind='stable')
    low,top = np.take_along_axis(p,order[...,:2,None],1),np.take_along_axis(p,order[...,2:,None],1)
    # The two roots and the two tips may come in different order.
    cross = np.linalg.norm(low[:,0]-top[:,0],axis=1)+np.linalg.norm(low[:,1]-top[:,1],axis=1)>np.linalg.norm(low[:,0]-top[:,1],axis=1)+np.linalg.norm(low[:,1]-top[:,0],axis=1)
    top[cross] = top[cross][:,::-1]
    roots,tips = [],[]
    for u in (1/6,.5,5/6):
        roots.append(low[:,0]*(1-u)+low[:,1]*u)
        tips.append(top[:,0]*(1-u)+top[:,1]*u)
    return np.concatenate(roots),np.concatenate(tips)


def tufts(cards, cover, i, rng, *, way=None, long=(16,25), lean=(20,68), tip=(-3,3.5), ratio=(.72,1.0)):
    """Places a tuft at each place `i` of the cover. Its root lies inside the hair and its tip at the surface."""
    n,high,edge = cover.n[i],cover.high[i],cover.edge[i]
    m = len(i)
    free = rng.normal(size=(m,3)) if way is None else way
    flat = unit(free-n*(free*n).sum(1,keepdims=True))
    # At the hairline the curls point away from the face and the neck.
    back = cover.s.at(cover.a[i],np.minimum(cover.t[i]+.06,1))-cover.s.at(cover.a[i],np.minimum(cover.t[i],.94))
    back = unit(back-n*(back*n).sum(1,keepdims=True))
    # Above the ears the curls hang over the skin and the top of the ear.
    angle = abs(cover.a[i])*10
    ear = c.smoothstep(76,84,angle)*c.smoothstep(112,102,angle)
    flat = unit(flat+back*(1.3*c.smoothstep(28,8,edge)*(1-ear))[:,None]+np.array([0,-1.2,0])*(ear*c.smoothstep(30,8,edge))[:,None])
    size = np.minimum(np.minimum(rng.uniform(*long,m),6+1.15*high),4+.85*np.maximum(edge,0))
    over = rng.uniform(*tip,m)*c.smoothstep(2,16,high)
    slope = np.cos(np.radians(rng.uniform(*lean,m)))
    slope = np.minimum(slope,np.clip((high*.92+over)/size,.12,1))
    grow = n*slope[:,None]+flat*np.sqrt(1-slope**2)[:,None]
    root = cover.p[i]+n*(over-size*slope)[:,None]-flat*(size*.5*c.smoothstep(8,26,edge)*np.sqrt(1-slope**2))[:,None]
    side = unit(np.cross(grow,n))
    turn = rng.normal(0,.55,m)[:,None]
    side = unit(side*np.cos(turn)+np.cross(grow,side)*np.sin(turn))
    # Each tuft catches the light a little differently, but the whole keeps the light of a round shape.
    light = unit(n+.26*rng.normal(size=(m,3))*c.smoothstep(2,14,high)[:,None]+.25*flat)
    small = size<13.5
    names = np.where(small,pick(rng,'short',8,m),pick(rng,'tuft',16,m))
    width = size/np.where(small,1.25,1.25)*rng.uniform(*ratio,m)*1.15
    cards.add(root,grow,side,light,size,width,names,bend=rng.normal(0,.16,m),flip=rng.random(m)<.5)


def edges(cards, cover, rng, count, reach, size, lift, part, names, before, along=2):
    """Short curls on the skin along the hairline."""
    s = cover.s
    line = s.p[:,0]
    step = np.r_[0,np.cumsum(np.linalg.norm(np.diff(line,axis=0),axis=1))]
    a = np.interp((np.arange(count)+rng.uniform(-.4,.4,count))/count*step[-1],step,np.arange(len(step)))*s.step-ROWS
    p,q = s.at(a,0*a),s.at(a,0*a+.05)
    _,skin,n = cards.hair.closest(p)
    into = q-p
    into = unit(into-n*(into*n).sum(1,keepdims=True))
    side = np.cross(into,n)
    # The hairs stand thinly in front and closer together behind.
    inside = reach[0]+(reach[1]-reach[0])*rng.random(count)**(.55 if part else 1)
    turn = rng.normal(0,.75,count)[:,None]
    flat = unit(into*np.cos(turn)+side*np.sin(turn))
    _,base,n = cards.hair.closest(skin+into*inside[:,None])
    long = rng.uniform(*size,count)*(.65+.35*c.smoothstep(before,4,inside))
    slope = np.radians(rng.uniform(*lift,count))[:,None]
    grow = unit(flat*np.cos(slope)+n*np.sin(slope))
    across = unit(np.cross(grow,n))
    tilt = rng.normal(0,.4,count)[:,None]
    across = unit(across*np.cos(tilt)+np.cross(grow,across)*np.sin(tilt))
    cards.add(base+n*.25,grow,across,unit(n+.2*rng.normal(size=n.shape)),long,long*rng.uniform(.6,.95,count),names,bend=rng.normal(0,.2,count),part=part,along=along,flip=rng.random(count)<.5)


def far_version(cards, start):
    """Makes the version for a large distance: a simpler closed layer and every fourth tuft, but larger."""
    def lower(mesh):
        inner = (mesh['f']<start).all(1)
        solid = {k:q[:start] for k,q in mesh.items() if k not in ('f','part')}
        solid.update(f=mesh['f'][inner],part=mesh['part'][inner])
        out = [simplify(solid)]
        rng = np.random.default_rng(5)
        for first,n,rows,part in cards.rows:
            use = rng.permutation(n)[:max(1,int(n*(.26 if part==0 else .22)))]
            ids = first+use[:,None]*2*rows+np.array([0,rows-1,rows,2*rows-1])[None]
            one = {k:q[ids].reshape(-1,*q.shape[1:]).copy() for k,q in mesh.items() if k not in ('f','part')}
            v = one['v'].reshape(-1,4,3)
            root = v[:,[0,2]].mean(1,keepdims=True)
            one['v'] = (root+(v-root)*(1.75 if part==0 else 1.45)).reshape(-1,3).astype(np.float32)
            f = (np.array([[0,1,3],[0,3,2]])[None]+np.arange(len(use))[:,None,None]*4).reshape(-1,3)
            one.update(f=f.astype(np.int32),part=np.full(len(f),part,np.uint8))
            out.append(one)
        base,whole = 0,{k:[] for k in out[0]}
        for q in out:
            for k in whole:
                whole[k].append(q[k]+base if k=='f' else q[k])
            base += len(q['v'])
        whole = {k:np.concatenate(q) for k,q in whole.items()}
        # The larger cards may reach into the skin.
        whole['v'] = whole['v'].astype(float)*1000-cards.hair.origin
        cards.hair.clear(whole)
        whole['v'] = ((whole['v']+cards.hair.origin)*.001).astype(np.float32)
        return whole
    return lower


def build(name,refresh=False):
    female = name=='afro_female'
    gender = 'female' if female else 'male'
    base = load_head(gender,gender,refresh)
    hair = Hair(name,gender,base,[0,1616 if female else 1647,0])
    obj = Obj('afro01')
    rng = [np.random.default_rng(310+k) for k in range(8)]
    cap = fit(obj.v[np.unique(obj.cut(0)[0])],female)
    s,along,tall,a,t = crown(hair,cap,rng[0])
    cover = Cover(s,along,tall,a,t)
    core(hair,obj,cover,female,rng[1])
    solid = sum(len(q['v']) for q in hair.items)
    cards = Cards(hair)
    root,tip = original(obj,female)
    i = cover.nearest((root+tip)/2)
    keep = cover.edge[i]>8
    tufts(cards,cover,i[keep],rng[2],way=(tip-root)[keep])
    tufts(cards,cover,cover.spread(1500,rng[3],lambda d: c.smoothstep(8,20,d)),rng[3],tip=(-9,-2),long=(17,26))
    tufts(cards,cover,cover.spread(3000,rng[4],lambda d: c.smoothstep(6,15,d)+1.3*np.exp(-np.square((d-15)/6))),rng[4])
    edges(cards,cover,rng[5],420,(6,14),(5,9),(14,48),0,pick(rng[5],'short',8,420),-4)
    edges(cards,cover,rng[5],2300,(-4.5,13),(3.5,8.5),(4,30),1,pick(rng[5],'edge',4,2300),-5,along=1)
    # Loose curly hairs stand out of the surface everywhere.
    i = cover.spread(1150,rng[6],lambda d: .1+c.smoothstep(1,14,d))
    n = cover.n[i]
    wild = unit(n+.55*rng[6].normal(size=n.shape))
    size = rng[6].uniform(13,25,len(i))*(.4+.6*c.smoothstep(2,18,cover.high[i]))
    side = unit(np.cross(wild,rng[6].normal(size=n.shape)))
    cards.add(cover.p[i]-n*(size*rng[6].uniform(.35,.65,len(i)))[:,None],wild,side,n,size,size*rng[6].uniform(.25,.4,len(i)),pick(rng[6],'frizz',4,len(i)),
              bend=rng[6].normal(0,.25,len(i)),part=1,flip=rng[6].random(len(i))<.5)
    line = layers.Hairline(hair,s,np.linspace(-ROWS,ROWS,400))
    scalp.grow(hair,[line],s,rng[7],count=12000,dense=(0,10),short=(2.,4.5),before=4,strength=(.35,.9),curl=2.2)
    hair.export([obj.source],'Afro',gender,
                'The outer shape follows the head and comes down to the skin at the hairline. The curl cards are cut into three. '
                'The tufts, the hairline, the loose hairs, the UVs and the textures are new.',lower=far_version(cards,solid))
    (ROOT/name/'hair_rm.txi').write_text('hair_shader 1\nhair_rough 0.55\nhair_shine 0.6\nhair_root 0.25\nhair_inside 1.0\nhair_vary 0.7\nhair_flow 1\n'
                                         'hair_tint 0.32 0.285 0.255\n',encoding='ascii')
