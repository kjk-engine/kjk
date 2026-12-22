"""Short hair for women, 4 to 7 centimetres long on top. It is swept back, a little messy, and short at the sides, so the ears are free.

The base is the MakeHuman short02 mesh. `cuts.sculpt` fits it to the male base head. Both base heads share one texture layout, so each
place on the male scalp has its place on the female scalp, and the hair keeps its height above the skin.
"""
import numpy as np
from scipy.ndimage import gaussian_filter, gaussian_filter1d

import buzz
import cuts
import layers
import scalp
from bastila import head_normal
from mesh import Hair, Obj, Surface, c, load_head, unit

ROWS, PLACES = 45, 49
MID = (ROWS-1)/2


def carry(old, new, p):
    """Moves points from one head to the other. A point keeps its height above the skin."""
    d,q,_ = old.closest(p)
    _,tri,w = old.skin.closest(q.reshape(-1,3))
    uv = (old.face['uv'][old.face['f'][tri]]*w[...,None]).sum(1)
    flat = Surface(np.c_[new.face['uv'],np.zeros(len(new.face['uv']))]*1000,new.face['f'])
    _,tri,w = flat.closest(np.c_[uv,np.zeros(len(uv))]*1000)
    at = new.face['f'][tri]
    v = (new.face['v'][at]*w[...,None]).sum(1).reshape(p.shape)
    n = unit((new.face['n'][at]*w[...,None]).sum(1)).reshape(p.shape)
    return v+n*d[...,None]


def to_hairline(hair, grid, rng):
    """Lets the rows over the forehead and the temples start at the female hairline, which is lower and rounder than the male one."""
    out = []
    wander = layers.blend(ROWS,12,rng,.9)
    for a,row in enumerate(grid):
        share = float(c.smoothstep(1.,.80,abs(a-MID)/MID))
        if share == 0:
            out.append(layers.even(row,PLACES)); continue
        # The row goes on over the skin in front of its first point, down the forehead.
        _,q,n = hair.closest(row[:1])
        q,n = q[0],n[0]
        way = unit(row[0]-row[3])
        front = []
        for _ in range(45):
            way = unit(way-n*(way@n))
            _,q,n = hair.closest((q+way*1.)[None])
            q,n = q[0],n[0]
            front.append(q+n*.6)
        whole = np.concatenate([np.array(front)[::-1],row])
        whole = layers.even(whole,400)
        d,q,_ = hair.closest(whole)
        k = buzz.inside(q,'female')-wander[a]
        first = int(np.argmax(k[:260]>0))
        old = int(np.argmin(np.linalg.norm(whole-row[0],axis=1)))
        first = round(old+(first-old)*share)
        out.append(layers.even(whole[first:],PLACES))
    p = np.array(out)
    return gaussian_filter(p,(.8,.0,0),mode='nearest')


def settle(hair, s, rng):
    """Gives the hair its height. It leaves the forehead in a slope, stands highest behind it, and lies close at the sides and the nape."""
    p = s.p
    m = p.shape[1]
    a = np.arange(ROWS)
    side = abs(a-MID)/MID
    d,q,n = hair.closest(p)
    n = np.stack([gaussian_filter1d(gaussian_filter1d(x,1.5,axis=1,mode='nearest'),1.,axis=0,mode='nearest') for x in np.moveaxis(n,-1,0)],-1)
    n = unit(n)
    along = np.r_[[np.r_[0,np.cumsum(np.linalg.norm(np.diff(x,axis=0),axis=1))] for x in q]]
    rest = along[:,-1:]-along
    top = c.smoothstep(.88,.35,side)[:,None]
    # The front row stands up a little unevenly, because the hair is swept back with the fingers.
    uneven = layers.blend(ROWS,9,rng,1.3)[:,None]*c.smoothstep(4,22,along)*c.smoothstep(110,50,along)*top
    most = 4.2+top*(9.5+2.5*np.exp(-np.square((along-42)/26)))+uneven
    slope = .17+.40*top
    # The first millimetres lie flat on the skin.
    limit = .3+.08*along+slope*3*np.logaddexp(0,(along-9)/3)
    limit = np.minimum(limit,2.2+.17*rest)
    high = -1.5*np.logaddexp(-limit/1.5,-most/1.5)
    high = np.maximum(gaussian_filter(high,(1.1,1.3),mode='nearest'),.35)
    out = gaussian_filter(q+n*high[...,None],(.7,1.,0),mode='nearest')
    d,q,n = hair.closest(out)
    out += n*np.maximum(np.minimum(.6+.13*along,2.6)-d,0)[...,None]
    out[:,0] = q[:,0]+.5*n[:,0]
    new = layers.Sheet(np.array([layers.even(row,m) for row in out]),0,head_normal)
    new.n = unit(gaussian_filter(new.n,(1.6,2.,0),mode='nearest'))
    return new


def build(name='pixie_female', refresh=False):
    male = Hair('short_male','male',load_head('male','male',False),[0,1647,0])
    hair = Hair(name,'female',load_head('female','female',refresh),[0,1616,0])
    obj = Obj('short02')
    ids = obj.strip(0,2).T
    rng = [np.random.default_rng(870+k) for k in range(9)]
    grid = np.array([layers.even(row,PLACES) for row in obj.v[ids]+cuts.sculpt(male,obj,ids,True)])
    grid = to_hairline(hair,carry(male,hair,grid),rng[0])
    s = settle(hair,layers.Sheet(grid,0,head_normal),rng[1])
    for lo,hi,card,flip in [(1.2,15,'shell0',False),(15,30,'shell1',False),(30,42.8,'shell0',True)]:
        layers.shell(hair,s,lo,hi,card,across=14,along=30,drop=1.2,sink=.16,flip=flip,start=.028,end=.972,bunch=1.15)
    side = lambda a: abs(a-MID)/MID
    top = lambda a,t: c.smoothstep(.95,.45,side(a))*c.smoothstep(.70,.42,t)
    # The hair of the forehead and the temples starts at the hairline and runs back.
    for a in np.arange(1.2,43.5,.85):
        mid = float(c.smoothstep(1,.40,side(a)))
        layers.lock(hair,s,a,rng[2].uniform(9,15),rng[2].uniform(0,.045),(rng[2].uniform(30,46)+rng[2].uniform(16,40)*mid)/s.length(a),f'root{rng[2].integers(5)}',rng[2],
                    across=2,along=12,lift=.8+rng[2].uniform(.8,2.6)*mid,dome=1.1,tilt=rng[2].normal(0,.5),drift=rng[2].normal(0,.7),wave=.6,rise=.30,fall=.3,end_lift=.7)
    # Thin pieces start one after another along the hairline and hide where the broad locks start.
    for a in np.arange(1.0,43.2,.34):
        t0 = max(rng[2].normal(.008,.012),0)
        layers.lock(hair,s,a+rng[2].normal(0,.12),rng[2].uniform(6,10),t0,t0+rng[2].uniform(28,52)/s.length(a),f'free{rng[2].integers(3,7)}',rng[2],across=1,along=9,
                    lift=rng[2].uniform(.4,1.2),dome=0,drift=rng[2].normal(0,.4),wave=.4,rise=.5,fall=.15,end_lift=.6,shape=.2,bunch=1.3)
    layers.thatch(hair,s,rng[3],400,lambda a,t: .95-.25*top(a,t),(30,48),(8,13),(1.0,1.8),drift=.8)
    # The longer pieces on top differ in length and height and cross one another, so the hair looks combed with the fingers.
    layers.thatch(hair,s,rng[4],190,top,(44,72),(7,13),(2.0,5.2),drift=1.9,shorter=.45)
    layers.thatch(hair,s,rng[5],80,top,(34,62),(4,8),(3.6,7.0),drift=2.6,shorter=.5)
    # A few short strands fall out of the front row to the side.
    for a,turn,drop,wide in [(25.4,-9,13,4.5),(30.2,8,18,4.5),(17.0,-6,11,4)]:
        edge = s.at(a,.006)[0]
        way = np.array([s.at(a+.4,.15)[0],s.at(a+.3,.08)[0]+[0,1.5,.8],s.at(a+.1,.035)[0]+[0,2.2,2.2],edge+[turn*.1,1.6,4.5],
                        edge+[turn*.5,-drop*.35,5.0],edge+[turn*.85,-drop*.72,3.2],edge+[turn,-drop,1.5]])
        p = layers.even(way,14)
        j = np.linspace(0,1,14)
        d,q,n = hair.closest(p)
        p = q+n*np.maximum(d,.9)[:,None]
        layers.ribbon(hair,p,np.cross(np.gradient(p,axis=0),n),n,wide*(1-.4*j),f'lock{rng[6].integers(2)}',across=1,part=1,curl=.1,swing=.12*j)
    layers.flyaways(hair,s,rng[6],260,(2,42),(.02,.92),reach=(12,34),lift=(.8,2.6),arc=(1,4),width=(6,10),where=lambda a,t: 1-.5*c.smoothstep(.75,1,side(a)),wild=.55)
    # Beside the forehead the hairs turn down toward the ears.
    a = np.linspace(.4,43.6,264)
    front = layers.Hairline(hair,s,a,toward=np.array([0,-1.7,0])*c.smoothstep(.55,.85,side(a))[:,None])
    t = np.linspace(.0,.985,150)
    sides = [layers.Hairline(hair,s,np.full(150,edge),t,inside=(step,0),grow=(.85,-.45),toward=np.array([0,-2.5,-.4])*c.smoothstep(.30,.16,t)[:,None]) for edge,step in [(0,1.5),(44,-1.5)]]
    nape = layers.Hairline(hair,s,np.linspace(0,44,120),1.,inside=(0,-1),grow=(1,0))
    layers.hairline(hair,front,rng[7],slant=12,over=False,thin=1.8)
    for line in sides:
        layers.rim(hair,line,rng[7],gap=1.3,inside=(4,10),beyond=(0,8),width=6)
    # In front of the ears the hair ends in fine hairs that grow down and thin out toward the face.
    for edge,step in [(0,1.5),(44,-1.5)]:
        t = np.linspace(.0,.20,60)
        burn = layers.Hairline(hair,s,np.full(60,edge),t,inside=(step,0),grow=(.2,0),toward=np.array([0,-2.2,-.9]))
        layers.fringe(hair,burn,rng[7],gap=1.0,width=6,before=(-2,9),reach=(7,15),height=.6,turn=17,points=5,thin=1.9)
    layers.rim(hair,nape,rng[7],gap=1.5,inside=(5,12),beyond=(2,11),width=7)
    scalp.grow(hair,[front,*sides,nape],s,rng[8],count=15000,dense=(-.5,7),short=(3,7),before=3,strength=(.3,.7),fine=[(front,12,1400,.55,18)])
    hair.export([obj.source],'Short and swept back','female',
                'The cap was moved to the female base head. The hairline, the height, the sides and the nape are new, and so are the strands, the loose hairs, the UVs and the textures.')
