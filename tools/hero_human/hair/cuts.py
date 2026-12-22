"""Fit and trim the MakeHuman short02 mesh on the male base head."""
import numpy as np
from scipy.interpolate import RBFInterpolator
from scipy.ndimage import gaussian_filter

import layers
import scalp
from bastila import head_normal
from mesh import Hair, Obj, c, load_head, unit

# The pairs are matching points on the source mesh and the new head.
LANDMARKS = [
    ((0,850,156),(0,56,115)), ((30,844,155),(30,61,106)),
    ((45,850,145),(45,57,96)), ((55,845,133),(57,37,89)),
    ((64,832,116),(66,28,77)), ((64,800,104),(69,4,66)),
    ((67,788,90),(72,-19,52)), ((70,806,68),(75,-7,42)),
    ((77,823,60),(79,2,34)), ((80,824,50),(82,5,21)),
    ((78,818,41),(80,1,6)), ((75,810,36),(74,-10,-6)),
    ((71,794,39),(69,-29,-11)), ((64,775,48),(61,-53,-6)),
    ((61,761,53),(53,-70,0)), ((55,755,21),(47,-79,-12)),
    ((42,754,4),(40,-85,-19)), ((29,751,-10),(26,-89,-28)),
    ((0,748,-22),(0,-91,-35)), ((0,776,-33),(0,-70,-55)),
    ((0,823,-46),(0,-21,-81)), ((0,863,-45),(0,26,-88)),
    ((0,903,-30),(0,72,-72)), ((0,934,14),(0,104,-32)),
    ((0,945,74),(0,123,37)), ((0,929,117),(0,114,82)),
    ((0,904,150),(0,96,116)), ((0,864,153),(0,68,120)),
    ((35,904,146),(35,90,111)), ((48,930,73),(48,104,39)),
    ((71,902,23),(73,71,-2)), ((64,878,-10),(68,47,-46)),
    ((58,849,-24),(61,15,-62)), ((52,813,-19),(57,-24,-53)),
    ((51,770,-8),(48,-64,-27)), ((78,853,10),(84,24,-19)),
    ((88,882,67),(85,51,39)), ((84,871,94),(80,53,67)),
    ((65,867,127),(63,60,92)), ((68,895,106),(72,76,71)),
    ((46,892,-19),(47,64,-55)), ((41,858,-37),(46,26,-74)),
    ((37,818,-36),(40,-18,-72)), ((32,773,-22),(34,-66,-44))
]


def sculpt(hair, obj, ids, close_cut):
    p = obj.v[ids]
    a,b = np.array(LANDMARKS,float).transpose(1,0,2)
    left = a[:,0]>0
    a = np.concatenate([a,a[left]*[-1,1,1]])
    b = np.concatenate([b,b[left]*[-1,1,1]])
    warp = RBFInterpolator(a,b-a,smoothing=40)
    v = p+warp(p.reshape(-1,3)).reshape(p.shape)
    # Keep the nape tight and let the longer hair bend over the top.
    across, down = np.indices(v.shape[:2])
    t = down/38
    front = c.smoothstep(0,.14,t)*c.smoothstep(.72,.22,t)*c.smoothstep(1,.43,abs(across-22)/22)
    v[...,0] += (-14 if not close_cut else 10)*front
    v[...,1] += (1.7*np.cos(across*.47+t*4)+1.4*np.sin(across*.81+t*9))*front
    v[...,2] -= 3*front
    v = gaussian_filter(v,(.84,.74,0),mode='nearest')
    d,q,n = hair.closest(v)
    # Blend the front roots into the scalp.
    anchor = c.smoothstep(2.4,0,down)*c.smoothstep(1,.54,abs(across-22)/22)
    v += (q+.8*n-v)*anchor[...,None]
    if close_cut:
        support = 1.65+6*front
        v += (q+n*support[...,None]-v)*.86
        v[...,1] += 13*c.smoothstep(30,38,down)
        v[...,0] += 9*front
        v[...,2] -= 5*front
    else:
        v += n*np.maximum(0, 3-d)[...,None]*(1-anchor[...,None])
        v += (q+5*n-v)*(.19+.25*front)[...,None]
        v[...,1] -= 4*front
        v[...,0] += 9*c.smoothstep(.03,.21,t)*c.smoothstep(.58,.26,t)*c.smoothstep(.64,.1,abs((across-30)/22))
        v[...,1] -= 5*np.exp(-((across-30)/2.3)**2)*front
        v[...,1] += 4*c.smoothstep(29,38,down)
        side = c.smoothstep(7,0,np.minimum(across,44-across))*c.smoothstep(10,18,down)
        v += (q+4*n-v)*side[...,None]*.61
    return gaussian_filter(v,(.53,.55,0),mode='nearest')-p


def settle(hair, s, rise, most, tip, soft):
    """Lets the hair leave the forehead in a slope and lie close to the neck at its tips.

    `rise` is the slope at the root, `most` the greatest height above the skin, and `tip` the height at the tips.
    `soft` says how far dents of the source mesh are smoothed out, in rows and in places along them.
    """
    p = s.p.copy()
    rows, m = p.shape[:2]
    # Over the forehead the source mesh hangs in front of its own roots. The way on the skin from the root to the crown replaces it there.
    far = round(.2*(m-1))
    k = np.clip(np.arange(m)/far,0,1)[None,:,None]
    chord = p[:,:1]*(1-k)+p[:,far:far+1]*k
    mid = c.smoothstep(1,.75,abs(np.arange(rows)-22)/22)[:,None,None]
    straight = mid*c.smoothstep(1.25,.75,np.arange(m)/far)[None,:,None]
    d,_,_ = hair.closest(p)
    _,q,n = hair.closest(p*(1-straight)+chord*straight)
    along = np.r_[[np.r_[0,np.cumsum(np.linalg.norm(np.diff(x,axis=0),axis=1))] for x in q]]
    rest = along[:,-1:]-along
    limit = np.minimum(np.minimum(.9+rise*along, tip+.2*rest), most)
    # The lower of the two heights, with a round passage between them.
    high = -1.2*np.logaddexp(-np.maximum(d,.8)/1.2,-limit/1.2)
    high = gaussian_filter(high,soft,mode='nearest')
    out = gaussian_filter(q+n*high[...,None],(.7,1.1,0),mode='nearest')
    # Below this height there is no room for the layers, and they would cut through one another.
    d,q,n = hair.closest(out)
    out += n*np.maximum(np.minimum(.7+.14*along,2.7)-d,0)[...,None]
    out[:,0] = q[:,0]+.7*n[:,0]
    new = layers.Sheet(np.array([layers.even(row,m) for row in out]),s.first,head_normal)
    # The light falls on the form of the whole hair and not on every small dent of the source mesh.
    new.n = unit(gaussian_filter(new.n,(1.8,2.2,0),mode='nearest'))
    return new


def forelocks(hair, s, rng):
    """A few thin strands that come loose from the hair over the forehead and fall down in one bow."""
    for a, turn, drop, wide in [(24.6,-13,38,7), (25.2,-16,31,5), (25.9,-9,43,5), (26.6,-13,27,4.5), (27.5,-6,20,4), (14.2,6,22,4.5), (13.4,9,14,3.5)]:
        turn, drop = turn+rng.normal(0,1.5), drop*rng.uniform(.9,1.1)
        edge = s.at(a,.004)[0]
        way = np.array([s.at(a+.6,.16)[0], s.at(a+.45,.10)[0]+[0,1.8,.6], s.at(a+.2,.045)[0]+[0,3.,2.5], edge+[turn*.05,2.5,6.5],
                        edge+[turn*.38,-drop*.28,7.5], edge+[turn*.8,-drop*.66,4.5], edge+[turn*.95,-drop,1.6]])
        p = layers.even(way,16)
        j = np.linspace(0,1,16)
        p[:,0] += layers.blend(16,2,rng,.8)*j
        d, q, n = hair.closest(p)
        p = q+n*np.maximum(d,1.1)[:,None]
        along = np.gradient(p,axis=0)
        layers.ribbon(hair, p, np.cross(along,n), n, wide*(1-.45*j), rng.choice(['lock0','lock1']), across=2, part=1, curl=.12, swing=.15*j)


def build(name,refresh=False):
    if name not in ('carth','short_male'):
        raise ValueError(name)
    base = load_head('male','male',refresh)
    hair = Hair(name,'male',base,[0,1647,0])
    obj = Obj('short02')
    ids = obj.strip(0,2).T
    short = name=='short_male'
    rng = [np.random.default_rng((270 if short else 370)+k) for k in range(8)]
    grid = obj.v[ids]+sculpt(hair,obj,ids,short)
    s = layers.Sheet(np.array([layers.even(row,49) for row in grid]),0,head_normal)
    # The hairline is uneven, and it lies farther back over the temples.
    a = np.arange(45)
    side = abs(a-22)/22
    back = 1.8+layers.blend(45,12,rng[6],1.)+3.2*np.exp(-np.square((side-.52)/.13))-1.2*np.exp(-np.square(side/.12))
    s = s.trimmed(np.maximum(back*c.smoothstep(.93,.75,side),0)/s.long)
    s = settle(hair,s,.36,10,2.4,(2.2,3.2)) if short else settle(hair,s,.42,14.5,2.4,(1.2,1.6))
    under = 1.6 if short else 2.
    for lo,hi,card,flip in [(1.2,15,'shell0',False),(15,30,'shell1',False),(30,42.8,'shell0',True)]:
        layers.shell(hair,s,lo,hi,card,across=14,along=30,drop=under,sink=.07,flip=flip,start=.034,end=.972,bunch=1.15)
    # The hair of the forehead and the temples starts at the hairline.
    for a in np.arange(1.2,43.5,.95):
        mid = c.smoothstep(1,.45,abs(a-22)/22)
        layers.lock(hair,s,a,rng[0].uniform(10,15),rng[0].uniform(0,.018),(rng[0].uniform(60,95)+(0 if short else 35)*mid)/s.length(a),f'root{rng[0].integers(5)}',rng[0],
                    across=2,along=10,lift=(1.+1.2*mid) if short else (1.4+1.8*mid),dome=1.2,tilt=rng[0].normal(0,.4),drift=rng[0].normal(0,.5),wave=.5,rise=.25,fall=.3,end_lift=.6)
    top = lambda a,t: c.smoothstep(1.05,.6,abs(a-22)/22)*c.smoothstep(.72,.45,t)
    if short:
        layers.thatch(hair,s,rng[1],560,lambda a,t: .95,(34,58),(9,14),(1.1,1.7))
        layers.thatch(hair,s,rng[2],110,top,(44,72),(9,14),(1.9,2.7))
    else:
        layers.thatch(hair,s,rng[1],420,lambda a,t: 1-.4*top(a,t),(42,70),(9,15),(1.5,2.6))
        layers.thatch(hair,s,rng[2],150,top,(70,115),(10,16),(2.6,4.4),drift=1.1)
        forelocks(hair,s,rng[3])
    mask = lambda a,t: 1-.5*c.smoothstep(.75,1,abs(a-22)/22)
    layers.flyaways(hair,s,rng[4],230 if short else 260,(2,42),(.02,.9),reach=(12,30) if short else (18,48),lift=(.8,2.2),arc=(.8,3) if short else (1,5),width=(6,10),where=mask,wild=.5)
    # Beside the forehead the hairs turn down toward the ears.
    a = np.linspace(.4,43.6,264)
    front = layers.Hairline(hair,s,a,toward=np.array([0,-1.7,0])*c.smoothstep(.55,.85,abs(a-22)/22)[:,None])
    sides = [layers.Hairline(hair,s,np.full(150,edge),np.linspace(.0,.985,150),inside=(step,0),grow=(.85,-.45),
                             toward=np.array([0,-2.5,-.4])*c.smoothstep(.30,.16,np.linspace(.0,.985,150))[:,None]) for edge,step in [(0,1.5),(44,-1.5)]]
    nape = layers.Hairline(hair,s,np.linspace(0,44,120),1.,inside=(0,-1),grow=(1,0))
    layers.hairline(hair,front,rng[5],slant=12,over=False,thin=1.7)
    for line in sides:
        layers.rim(hair,line,rng[5],gap=1.7,inside=(4,9),beyond=(0,5),width=6)
    layers.rim(hair,nape,rng[5],gap=1.6,inside=(5,12),beyond=(1,9),width=7)
    scalp.grow(hair,[front,*sides,nape],s,rng[7],count=15000,dense=(1.5,9),short=(3,7),before=3.5,strength=(.25,.7),fine=[(front,11,1300,.5,18)])
    hair.export([obj.source], 'Short cut' if short else 'Carth', 'male',
                'The cap follows the male base head. The hairline, the sideburns, the crown and the nape have been reshaped. The strands, the loose hairs, the UVs and the textures are new.')
