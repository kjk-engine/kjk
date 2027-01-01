"""Combine MakeHuman's pulled hair, ponytail and plait."""
import numpy as np
from scipy.ndimage import gaussian_filter

import layers
import scalp
import strands
from bastila import head_normal, lifted, metal, pulled, surface, tail
from mesh import Hair, Obj, c, load_head, sat, subdivide, tris, unit

# The hair is tied in the middle of the nape.
MIDDLE = np.zeros(3)


def fit(p):
    """Fits the cap, which was made for Bastila, to the wider temples of the base head."""
    x,y,z = np.moveaxis(p,-1,0)
    top = c.smoothstep(-70,40,y)
    return np.stack([x*(1+.026*top), y-3*c.smoothstep(60,102,z)*top, z+3*top],-1)


def calm(old,new):
    """The surface `new` with a smooth change from `old` above the ears. There the nearest skin jumps between the ear and the head, which would bend the hair sharply."""
    a,t = np.arange(-18,19)[:,None],np.linspace(0,1,old.p.shape[1])[None]
    move = new.p-old.p
    soft = gaussian_filter(move,(1.6,4.5,0),mode='nearest')
    share = (c.smoothstep(6.5,8.5,abs(a))*c.smoothstep(.05,.16,t))[...,None]
    return layers.Sheet(old.p+move*(1-share)+soft*share,-18,head_normal)


def over(hair,s,step=.25):
    """The same surface with finer rows, lifted off the ears. The rows in front of an ear and behind it are 4 cm apart."""
    a,t = np.meshgrid(np.arange(-18,18+step/2,step),np.linspace(0,1,s.p.shape[1]),indexing='ij')
    # Behind the ear the hair starts on the skin again.
    gap = 4-3.2*c.smoothstep(12,14,abs(a))*c.smoothstep(.12,0,t)
    return layers.Sheet(lifted(hair,s.at(a,t),gap,(3.2,1.6)),-18,lambda g: s.normal(a,t),step)


def combed(hair,s,rng,most=10.,steep=.36):
    """The same surface with a hairline that is not even. The first centimetre of the hair lies flat on the skin, and the ends keep their place at the tie."""
    a = np.arange(-18,19)
    uneven = layers.blend(37,11,rng,1.)*c.smoothstep(12,8,abs(a))+2.2*np.exp(-np.square(a/1.3))-1.5*np.exp(-np.square((abs(a)-4.5)/1.6))
    s = s.trimmed(np.maximum(3-uneven,0)/s.long)
    return calm(s,layers.flat_edge(hair,s,head_normal,rows=c.smoothstep(13.5,11.5,abs(a)),most=most,steep=steep))


def front_edge(hair,s,rng,rows=np.arange(-11.6,11.7,.30)):
    """Thin pieces that start one after another along the hairline. They hide where the broad locks start."""
    for a in rows:
        t0 = max(rng.normal(.010,.012),0)
        layers.lock(hair,s,a+rng.normal(0,.1),rng.uniform(7,12),t0,t0+rng.uniform(45,85)/s.length(a),f'free{rng.integers(3,7)}',rng,across=1,along=9,
                    lift=rng.uniform(.5,1.3),dome=0,drift=rng.normal(0,.25),wave=.4,rise=.5,fall=.15,end_lift=.6,shape=.2,bunch=1.3)


def pocket(hair,s):
    """A closed layer on the skin above each ear. The hair over it stands up to 17 mm away from the head to clear the ear, so one looks in under it from behind when the head bends down."""
    for side in (-1,1):
        a,t = np.meshgrid(np.linspace(8.2,10.3,6),np.linspace(.03,.26,10),indexing='ij')
        _,q,n = hair.closest(s.at(side*a,t))
        layers.add(hair,gaussian_filter(q+1.2*n,(.6,.8,0),mode='nearest'),n,strands.place('shell0',(a-8.2)/2.1,t),t,depth=.3)
        hair.items[-1]['care'] = layers.ALWAYS


def plait(hair, obj, rng):
    line = lambda t: np.stack([8*np.sin(5*t),-75-407*t*.77,np.interp(616-407*t,[209,319,400,480,555,616],[-131,-141,-146,-137,-111,-71])],-1)
    for i in [*range(1,31),*range(39,87)]:
        faces,tex = obj.cut(i)
        pairs,idx = np.unique(np.c_[faces.ravel(),tex.ravel()],axis=0,return_inverse=True)
        p,uv,quads = obj.v[pairs[:,0]],obj.tex[pairs[:,1]],idx.reshape(-1,4)
        if i<=3:
            p,uv,quads = subdivide(p,uv,quads)
        x,y,z = p.T
        t = sat((616-y)/407)
        # Cinch the plait at the band. Keep the three original woven pieces.
        scale = np.interp(y,[209,319,350,490,580,600,616],[.81,.8,.69,.65,.59,.39,.30])
        back = np.interp(y,[209,319,418,502,560,616],[-64,-67,-73,-66,-46,-26])
        center = line(t)
        v = center+np.stack([(x-5)*scale,np.zeros_like(t),(z-back)*scale*1.22],1)
        n = unit(v-center)
        if i==30:
            hair.add(v,tris(quads),np.zeros_like(uv),n,1,t,c.smoothstep(.04,1,t),part=2)
            continue
        if i<=3:
            s = (uv[:,1]-uv[:,1].min())/np.ptp(uv[:,1])
            length = (uv[:,0].max()-uv[:,0])/np.ptp(uv[:,0])
            texture = strands.place(f'shell{i%2}',.06+s*.30+.28*(i-1),.02+.96*length)
        else:
            ids = obj.strip(i)
            s = np.isin(pairs[:,0],ids[0]).astype(float)
            texture = strands.place(f'free{3+i%4}',s,(t-t.min())/np.ptp(t))
        hair.add(v,tris(quads),texture,n,.73 if i<=3 else .96,t,c.smoothstep(.04,1,t))
    # Short hairs stand out of the plait.
    for _ in range(90):
        t0 = rng.uniform(0,.92)
        k = np.linspace(0,1,6)
        t = np.minimum(t0+rng.uniform(.04,.12)*k,1)
        a = rng.uniform(0,2*np.pi)+rng.normal(0,.6)*k
        n = np.stack([np.sin(a),0*a,np.cos(a)],1)
        r = 12*np.interp(t0,[0,.1,.75,1],[.8,1.2,1,.5])+rng.uniform(3,9)*k**.8
        p = line(t)+n*r[:,None]
        side = np.cross(np.gradient(p,axis=0),n)
        layers.ribbon(hair,p,side,n,rng.uniform(4,7),f'fly{rng.integers(3)}',strand=(t0,t[-1]),swing=c.smoothstep(.04,1,t))


def build(name,refresh=False):
    base = load_head('female','female',refresh)
    hair = Hair(name,'female',base,[0,1616,0])
    obj = Obj('ponytail01')
    rng = [np.random.default_rng(170+k) for k in range(8)]
    s = surface(obj, crown=.2, tie=MIDDLE, fit=fit)
    low = combed(hair,s,rng[6])
    s = over(hair,low)
    # The closed layer starts a centimetre behind the hairline, where it is hidden.
    pulled(hair,s,rng[0],tie=MIDDLE,start=.05,loose=165,fit=fit,under=.3,high=(1.6,3.0),root=(0.,.035),skip=0.,ears=22)
    # Without these pieces the painted scalp shows in front of the closed layer, so they count more when triangles are taken out.
    hair.care = 9.
    front_edge(hair,s,rng[7],np.arange(-11.6,11.7,.26))
    hair.care = 1.
    pocket(hair,low)
    front = layers.Hairline(hair,s,np.linspace(-11.2,11.2,200))
    back = [layers.Hairline(hair,s,np.linspace(lo,hi,90)) for lo,hi in [(-18,-11.8),(11.8,18)]]
    layers.hairline(hair,front,rng[1],slant=18,thin=1.8)
    for line in back:
        layers.fringe(hair,line,rng[2],gap=2.2,width=8,before=(.5,8),reach=(12,22),height=1.4,slant=-30,turn=12)
    sources = [obj.source]
    if name == 'braid_female':
        braid = Obj('braid01')
        plait(hair,braid,rng[3])
        sources.append(braid.source)
        label = 'Low braid'
    else:
        tail(hair,obj,rng[3],shift=MIDDLE)
        label = 'Ponytail'
    metal(hair,None,shift=MIDDLE)
    scalp.grow(hair,[front,*back],s,rng[4],dense=(-.5,6),before=2.5,strength=(.3,.8),fine=[(front,13,1500,.55,16)])
    hair.export(sources,label,'female',
                'The cap follows the female base head. The tied hair clears the back. The strands, the hairline, the loose hairs, the UVs and the textures are new.')
