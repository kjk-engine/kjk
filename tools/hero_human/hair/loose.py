"""Shape the MakeHuman long01 mesh into long hair and into a bob. Both have a parting over the forehead."""
import numpy as np
from scipy.interpolate import LinearNDInterpolator, NearestNDInterpolator
from scipy.ndimage import gaussian_filter

import layers
import scalp
from bastila import head_normal
from mesh import Hair, Obj, c, load_head, unit

# The rows of the surface run from the front edge on her right (-SIDE) around the back (0) to the front edge on her left (SIDE).
SIDE = 20
# The rows up to this one start at the whorl on the crown. The others start along the parting.
WHORL = 6.0
# The lowest height of the hairline for places from the nape to the forehead.
LOWEST = ([-60, -20, 8, 34, 62, 84, 100], [-78, -52, 12, 4, 9, 26, 46])


def shape(p, bob):
    """Bends the source mesh around the head."""
    x,y,z = np.moveaxis(p,-1,0)
    # Bend the front edges around the temples and expose the eyes.
    front = c.smoothstep(35,119,z)
    temple = c.smoothstep(754,666,y)*front
    top = c.smoothstep(675,784,y)
    side = c.smoothstep(3,62,abs(x))*np.sign(x)
    back = c.smoothstep(24,-48,z)
    u = x*1.03 + side*(10*temple+4*c.smoothstep(740,655,y))
    u += 3*side*top
    v = y-674+3*top
    w = z-20 + 7*front - 15*back
    w += c.smoothstep(670,600,y)*(14 if bob else 7)*front
    if bob:
        lower = c.smoothstep(688,565,y)
        u -= side*(12*lower+15*back*lower)
        w += 17*lower+16*c.smoothstep(660,565,y)*c.smoothstep(16,87,z)
    else:
        lower = c.smoothstep(640,440,y)
        v += np.maximum(0,535-y)*.24
        w -= 6*lower
        u *= 1-.10*c.smoothstep(560,150,y)
    return np.stack([u,v,w],-1)


def chart(obj, bob, places=90):
    """Reads the cap of the source mesh in rows that follow its strands from the parting to the tips."""
    faces, tex = obj.cut(0)
    pairs, idx = np.unique(np.c_[faces.ravel(),tex.ravel()],axis=0,return_inverse=True)
    p, uv, quads = obj.v[pairs[:,0]], obj.tex[pairs[:,1]], idx.reshape(-1,4)
    halves = []
    for right in (True, False):
        mine = (uv[:,0]<.31) if right else (uv[:,0]>.31)
        x = uv[:,0] if right else .62-uv[:,0]
        edges, count = np.unique(np.sort(np.stack([quads,np.roll(quads,-1,1)],-1).reshape(-1,2),axis=1),axis=0,return_counts=True)
        rim = edges[(count==1) & mine[edges[:,0]]]
        a, b = rim.T
        level = np.linspace(.985,.02,500)
        lo, hi = np.zeros(500), np.zeros(500)
        for k,v in enumerate(level):
            m = ((uv[a,1]-v)*(uv[b,1]-v)<=0) & (uv[a,1]!=uv[b,1])
            s = (v-uv[a[m],1])/(uv[b[m],1]-uv[a[m],1])
            cross = x[a[m]]+s*(x[b[m]]-x[a[m]])
            lo[k], hi[k] = cross.min(), cross.max()
        # Above the crown the rows end at the parting. The outer edge there goes straight on.
        widest = np.where(level>.64, hi[level<=.64].max(), hi)
        linear = LinearNDInterpolator(np.c_[x,uv[:,1]][mine],p[mine])
        nearest = NearestNDInterpolator(np.c_[x,uv[:,1]][mine],p[mine])
        rows = []
        for r in np.linspace(.004,.996,SIDE+1):
            across = lo+r*(widest-lo)
            inside = np.flatnonzero(across<=hi+1e-5)
            q = np.c_[across,level][inside[0]:]
            read = linear(q)
            read[np.isnan(read[:,0])] = nearest(q[np.isnan(read[:,0])])
            rows.append(layers.even(gaussian_filter(read,(2,0),mode='nearest'),places))
        halves.append(np.array(rows))
    first, second = halves
    # Both halves meet at the back of the head.
    middle = .5*(first[-1:]+second[-1:])
    return shape(np.concatenate([first[:-1],middle,second[:-1][::-1]]),bob)


def drape(hair, obj, bob, rng):
    """The surface of the hair. It follows the head to the ears and falls onto the shoulders and the back from there."""
    p = chart(obj, bob)
    rows, m = p.shape[:2]
    a = np.arange(-SIDE,SIDE+1)
    # The parting is not quite straight.
    start = p[:,0].copy()
    start[:,0] = 0
    whorl = np.array([np.interp(WHORL,abs(a[SIDE:]),q) for q in start[SIDE:].T])
    behind = c.smoothstep(WHORL+2.5,WHORL-1,abs(a))
    start = start*(1-behind[:,None])+(whorl+np.stack([1.6*np.sin(a/WHORL*1.4),0*a,-1.5*np.cos(a/WHORL*1.4)],1))*behind[:,None]
    start[:,0] += 1.2*np.sin(start[:,2]*.09)
    far = round((.30 if bob else .16)*(m-1))
    k = np.clip(np.arange(m)/far,0,1)[None,:,None]
    chord = start[:,None]*(1-k)+p[:,far:far+1]*k
    straight = np.maximum(behind,0 if bob else .6)[:,None]*c.smoothstep(1.2,.6,np.arange(m)/far)[None]
    p = p*(1-straight[...,None])+chord*straight[...,None]
    p[:,0] = start
    # The front edge lies behind the end of the brow.
    front = c.smoothstep(SIDE-7,SIDE,abs(a))[:,None]*c.smoothstep(80,52,p[...,1])*c.smoothstep(-60,-10,p[...,1])
    p += front[...,None]*np.stack([np.broadcast_to(5*np.sign(a)[:,None],front.shape),0*front,0*front-10],-1)
    d,q,n = hair.closest(p)
    along = np.r_[[np.r_[0,np.cumsum(np.linalg.norm(np.diff(x,axis=0),axis=1))] for x in q]]
    # The hair stands up a little beside the parting and lies on the head from there.
    edge = c.smoothstep(SIDE-5,SIDE,abs(a))[:,None]
    limit = np.minimum(.7+(.42-.24*edge)*along, (15. if bob else 12.)-4*edge)
    high = -1.2*np.logaddexp(-np.maximum(d,.8)/1.2,-limit/1.2)
    high = np.maximum(gaussian_filter(high,(1.5,2),mode='nearest'),np.minimum(.7+.16*along,3.4))
    on = c.smoothstep(2,42,p[...,1]+8*edge)
    p = p*(1-on[...,None])+(q+n*high[...,None])*on[...,None]
    p[:,1:] = gaussian_filter(p,(1.,1.6,0),mode='nearest')[:,1:]
    if bob:
        # The hair hangs straight down from the widest place of the head and does not follow the nape.
        d,_,n = hair.closest(p)
        behind = c.smoothstep(17,11,abs(a))[:,None]*c.smoothstep(-75,-45,p[...,1])*c.smoothstep(75,45,p[...,1])
        p += n*(np.maximum(12-d,0)*behind)[...,None]
        flat = p*[1,0,1]-[0,0,8]
        wide = np.linalg.norm(flat,axis=-1)
        hang = wide.copy()
        for j in range(1,m):
            hang[:,j] = np.maximum(hang[:,j],hang[:,j-1]-.14*np.maximum(p[:,j-1,1]-p[:,j,1],0)*(p[:,j,1]<70))
        hang = wide+(hang-wide)*c.smoothstep(16,9,abs(a))[:,None]
        p += unit(flat)*gaussian_filter(hang-wide,(1.2,2),mode='nearest')[...,None]
        # The hair is cut to the jaw. It is a little longer at the front than at the nape.
        cut = -98-17*c.smoothstep(4,SIDE,abs(a))+layers.blend(rows,5,rng,1.2)
        out = []
        for row,low in zip(p,cut):
            fine = layers.even(row,400)
            below = np.flatnonzero(fine[:,1]<low)
            out.append(layers.even(fine[:below[0] if len(below) else None],m))
        p = np.array(out)
        # The ends turn in to the neck.
        t = np.linspace(0,1,m)[None,:,None]
        axis = p*[0,1,0]+[0,0,8]
        p -= unit(p-axis)*(11*c.smoothstep(.62,1,t)**1.5)
        p += unit(p-axis)*(4*np.exp(-np.square((t-.66)/.17)))
    else:
        t = np.linspace(0,1,m)[None,:,None]
        bend = c.smoothstep(.3,.75,t)
        p += bend*np.stack([5*np.sin(p[...,1]*.030+a[:,None]*.21),0*p[...,1],5*np.cos(p[...,1]*.034+a[:,None]*.35)],-1)
        p[...,1] += (layers.blend(rows,7,rng,9.)[:,None]*t[...,0]**3)
    # The hair keeps clear of the ears, the neck, the shoulders and the back.
    for turn in range(14):
        low = p[...,1]<-60
        d,_,n = hair.closest(p[low],True)
        gap = np.zeros(p.shape)
        gap[low] = n*np.maximum((5. if bob else 9.)-d,0)[...,None]
        high_ = (p[...,1]>-92)&(p[...,1]<40)
        d,_,n = hair.closest(p[high_])
        gap[high_] += n*np.clip(np.where(p[high_][:,1]<20,3.2,.6)-d,0,5)[...,None]
        for eye in hair.eyes:
            away = p-eye
            gap += np.maximum(29-np.linalg.norm(away,axis=-1),0)[...,None]*unit(np.array([np.sign(eye[0]),0,-.35]))
        gap[:,:4] = 0
        if turn < 11:
            gap = gaussian_filter(gap,(.7,1.4,0),mode='nearest')
        p += gap
        if turn < 11:
            smooth = gaussian_filter(p,(.5,1.,0),mode='nearest')
            free = c.smoothstep(30,-10,p[...,1])[...,None]
            p[:,1:-1] += ((smooth-p)*free)[:,1:-1]
    s = layers.Sheet(np.array([layers.even(row,m) for row in p]),-SIDE,outward)
    s.n = unit(gaussian_filter(s.n,(1.6,2.4,0),mode='nearest'))
    return s


def outward(p):
    """The direction away from the head, and below it away from the neck."""
    x,y,z = np.moveaxis(p,-1,0)
    hang = c.smoothstep(-20,-90,y)
    return unit(np.stack([x*1.1,np.maximum(y-14,0)*(1-hang),z-21+16*hang],-1))


def crossing(hair, line, rng, bob):
    """Thin pieces and short hairs that start one after another along the parting, up to two millimetres beyond its middle."""
    inner = lambda a: float(abs(a)<SIDE-1.2)
    layers.fringe(hair,line,rng,gap=2.6,width=8,before=(-2,2.2),reach=(9,46),height=1.0,slant=0,turn=8,points=7,over=True,keep=inner)
    layers.fringe(hair,line,rng,gap=1.8,width=6,before=(.5,3.2),reach=(6,13),height=.35,slant=0,turn=20,points=5,keep=inner)


def build(name,refresh=False):
    base = load_head('female','female',refresh)
    hair = Hair(name,'female',base,[0,1616,0])
    obj = Obj('long01')
    bob = name=='bob_female'
    rng = [np.random.default_rng((470 if bob else 570)+k) for k in range(9)]
    s = drape(hair,obj,bob,rng[0])
    # Beside the parting the hair lies on the skin and rises slowly from there. The rows of the whorl keep their form.
    a = abs(np.arange(-SIDE,SIDE+1))
    look = s.n
    s = layers.flat_edge(hair,s,outward,start=.3,slope=.10,bend=13,steep=.34,most=15. if bob else 12.,rows=c.smoothstep(WHORL-1.5,WHORL+1.5,a),fade=(.34,.5) if bob else (.17,.26))
    s.n = unit(gaussian_filter(s.n*.6+look*.4,(1.2,2.,0),mode='nearest'))
    end = .965 if bob else .93
    for lo,hi,card,flip in [(-SIDE+.15,-10,'shell0',False),(-10,0,'shell1',False),(0,10,'shell0',True),(10,SIDE-.15,'shell1',True)]:
        layers.shell(hair,s,lo,hi,card,across=10,along=44,drop=1.9,sink=.10 if bob else .05,flip=flip,start=.006 if bob else .003,end=end,bunch=1.25)
    # The first locks start at the parting and at the whorl. They lie like roof tiles: each one is tilted, so it lies above the one behind it and does not cut through it.
    # At the front the hair turns down sharply at the temple. The locks need more points there, or their flat parts would cut through one another.
    for a in np.arange(-SIDE+.5,SIDE-.4,.62):
        reach = rng[1].uniform(.62,.98) if bob else rng[1].uniform(.34,.60)
        layers.lock(hair,s,a,rng[1].uniform(16,24),rng[1].uniform(0,.010 if bob else .005),reach,f'root{rng[1].integers(5)}',rng[1],across=2,along=30 if abs(a)>8 and not bob else 16,
                    uneven=0.,lift=1.05,dome=0.,tilt=1.1*(-1 if a>0 else 1),drift=.35*np.sin(a*2.1),wave=.35,rise=.25,fall=.2,end_lift=.7,shape=.4,bunch=1.5,skip=.03 if bob else .042)
    rows = (-SIDE+.6,SIDE-.6,34)
    if bob:
        layers.stack(hair,s,rng[2],270,lambda a,t: .9,(80,150),(11,19),rows=rows,places=(.06,.86,18),along=14,shorter=.1,drift=.3)
    else:
        layers.stack(hair,s,rng[2],270,lambda a,t: .9,(130,230),(12,21),rows=rows,places=(.04,.90,24),along=20,shorter=.45,drift=.35)
    # Thin locks lie loosely on top and frame the face.
    for k in range(70 if bob else 90):
        a = rng[3].uniform(-SIDE+.2,SIDE-.2) if k%3 else rng[3].choice([-1,1])*(SIDE-abs(rng[3].normal(0,1.1)))
        # Each starts beside the parting under the short hairs or far below it, so that no blunt start shows on top of the head.
        t = rng[3].uniform(0,.015) if k%2 else rng[3].uniform(.30,.55)
        layers.lock(hair,s,a,rng[3].uniform(4,8),t,min(1,t+rng[3].uniform(.3,.6)),f'lock{rng[3].integers(2)}',rng[3],across=1,along=12,lift=rng[3].uniform(4.6,6.6),
                    dome=0,drift=rng[3].normal(0,.7),wave=.9,rise=.3,fall=.2,end_lift=.8,shape=0.,part=1)
    layers.flyaways(hair,s,rng[4],300,(-SIDE+.5,SIDE-.5),(.01,.85),reach=(35,80) if bob else (45,120),lift=(.8,2.4),arc=(.7,3.4),width=(6,10))
    # The hairline lies along the front edge as far as the temple.
    temple = .30 if bob else .15
    sides = [layers.Hairline(hair,s,np.full(150,float(edge)),np.linspace(.0,temple,150),inside=(-np.sign(edge)*1.2,0),grow=(.85,-.5)) for edge in (-SIDE,SIDE)]
    for line in sides:
        layers.rim(hair,line,rng[5],gap=1.5,inside=(4,10),beyond=(0,6),width=6)
    parting = [layers.Hairline(hair,s,np.linspace(lo,hi,160),0.) for lo,hi in [(-SIDE,-WHORL),(WHORL,SIDE)]]
    # Hairs of both sides start on the parting and a little beyond it, so they cross it, and no line of skin runs through.
    for line in parting:
        crossing(hair,line,rng[7],bob)
    scalp.grow(hair,[*sides,*parting],s,rng[6],count=11000,dense=(-3,4.5),short=(4,9),before=1.4,strength=(.25,.7),lowest=LOWEST,partings=parting,fine=[(line,12,700,.55,16) for line in sides])
    for item in hair.items:
        item['swing'] = c.smoothstep(-33,-140 if bob else -495,item['v'][:,1])
    hair.export([obj.source], 'Bob' if bob else 'Long hair', 'female',
                'The surface follows the female base head and lies on the shoulders. The parting, the crown, the hairline, the strands, the loose hairs, the UVs and the textures are new.')
