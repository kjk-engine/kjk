"""Reshape the lower back and butt of the female base body, make the briefs, and bake the matching skin maps.

  python sculpt_female_low_back.py               shape, briefs and skin maps
  python sculpt_female_low_back.py --shape-only  shape and briefs only

The lower back now goes down from the bra with a gentle hollow, and the butt starts at the waistband.
Before this step the back ran outward in one straight slope from the bra to the waistband.
After that, `female_glute_fold.py` lowers and rounds the bottom of the butt and blends it into the back of the thigh.
It also changes how much of that skin follows the pelvis and the thigh, so the outputs hold skin weights too.
Then `knee_cap.py` gives the front of the knees a kneecap, in the shape and in the normal map.
Last, `female_briefs.py` makes the briefs on the finished body. The bra stays as it is.

Reads (in work_mpfb/mhr_body_killtest/v2):
  - female_stage_a_bind.npz, female_chest_morphs_bind.npz
  - underwear/female_mhr_underwear_stage_a.npz
  - skin_4k/female_v3 (through the bake in sculpt_female_posterior_a3.py)
Writes:
  - female_low_back_bind.npz
  - underwear/female_mhr_underwear_low_back.npz
  - skin_4k/female_v3_low_back/
The exporter uses the three outputs together, or none of them.

The chest, the front, the bra, the arms and everything below the middle of the thigh keep their exact positions.
Export both bodies afterwards. The male body uses the female shape for its gender slider.
"""
import json,sys,tempfile
from pathlib import Path
import numpy as np
sys.dont_write_bytecode=True; sys.path.insert(0,str(Path(__file__).resolve().parent))
import sculpt_female_posterior_a3 as A3
import knee_cap as KC; import female_glute_fold as GF; import female_briefs as BR
V2=A3.V2_DIR
IN_B=V2/'female_stage_a_bind.npz'; IN_U=V2/'underwear/female_mhr_underwear_stage_a.npz'; IN_C=V2/'female_chest_morphs_bind.npz'
OUT_B=V2/'female_low_back_bind.npz'; OUT_U=V2/'underwear/female_mhr_underwear_low_back.npz'; OUT_S=V2/'skin_4k/female_v3_low_back'
ARMS=.25  # metres from the middle: past the hips there are only arms at these heights, and they must not move

# Where the back surface should be: depth z in mm for each height y (mm) and distance from the middle |x| (mm).
Y=   [1180, 1160, 1140, 1120, 1100, 1080, 1060, 1040, 1020, 1000,  980,  960,  940,  920,  900,  880]
TARGET={
 30: [ -42,-40.5,-39.5,-38.5,-38.5,  -40,-43.5,-49.5,  -58,  -68,-81.5,-96,-108,-116.5,-120,-118],
 60: [ -35,  -31,-30.5,  -31,  -33,-35.5,-40.5,  -47,-55.5,  -67,-81.5,-96,-108,-115.5,-118.5,-116],
 90: [ -17,   -9,   -7,  -11,  -22,  -27,-32.5,  -40,-48.5,  -59,  -72,-86,-98,-106.5,-111,-110],
 120:[None, None, None, None, None,   -3,  -15,-25.5,  -37,-47.5,  -59,-71,-80.5,-87,  -90,-89.5]}
SHIFT_150={1080:0,1060:4,1040:7,1020:9,1000:10,980:9,960:6,940:3,920:1,900:0}  # mm forward at |x| = 150
MID= [ -38,-34.5,-33.5,-32.5,-32.5,-35,-40,-46.5,-54.5,-64.5,-75.5,-86,-93,-95,-90,-73]  # the middle line
SIDE=.78; FOLD=(858.0,884.0); TOP=(1150.0,1179.0); FRONT=(-25.0,14.0)

ss=lambda t:(lambda u:u*u*(3-2*u))(np.clip(t,0,1))
def spline(xk,yk,x):
    xk=np.asarray(xk,float); yk=np.asarray(yk,float); o=np.argsort(xk); xk,yk=xk[o],yk[o]; n=len(xk); h=np.diff(xk); A=np.eye(n); r=np.zeros_like(yk)
    for i in range(1,n-1): A[i,i-1]=h[i-1]; A[i,i]=2*(h[i-1]+h[i]); A[i,i+1]=h[i]; r[i]=6*((yk[i+1]-yk[i])/h[i]-(yk[i]-yk[i-1])/h[i-1])
    m=np.linalg.solve(A,r); x=np.clip(x,xk[0],xk[-1]); i=np.clip(np.searchsorted(xk,x)-1,0,n-2); t=x-xk[i]; H_=h[i]
    if yk.ndim==2: t=t[:,None];H_=H_[:,None]
    return yk[i]+t*((yk[i+1]-yk[i])/H_-H_*(2*m[i]+m[i+1])/6)+t*t*m[i]/2+t**3*(m[i+1]-m[i])/(6*H_)
def blur(Z,s,ax):
    r=int(3*s+.5); k=np.exp(-.5*(np.arange(-r,r+1)/s)**2); P=np.pad(Z,[(r,r) if a==ax else (0,0) for a in range(2)],mode='edge'); n=np.isfinite(P); Q=np.where(n,P,0)
    f=lambda M:np.apply_along_axis(lambda v:np.convolve(v,k,'valid'),ax,M.astype(float)); w=f(n); return np.where(w>.3*k.sum(),f(Q)/np.maximum(w,1e-9),np.nan)
def height(V,F,xs,ys):
    """the rear surface z on a grid of |x| and y, mean of the left and right side"""
    out=[]
    for sx in (1,-1):
        Z=np.full((len(ys),len(xs)),np.nan); T=(V*[sx,1,1])[F]; dx=xs[1]-xs[0]; dy=ys[1]-ys[0]
        ok=(T[:,:,1].max(1)>=ys[0])&(T[:,:,1].min(1)<=ys[-1])&(T[:,:,0].max(1)>=xs[0])&(T[:,:,0].min(1)<=xs[-1])&(T[:,:,2].min(1)<30)
        for t in T[ok]:
            i0=max(int(np.ceil((t[:,0].min()-xs[0])/dx)),0); i1=min(int((t[:,0].max()-xs[0])//dx),len(xs)-1); j0=max(int(np.ceil((t[:,1].min()-ys[0])/dy)),0); j1=min(int((t[:,1].max()-ys[0])//dy),len(ys)-1)
            if i1<i0 or j1<j0: continue
            a,b,c=t; d=(b[0]-a[0])*(c[1]-a[1])-(c[0]-a[0])*(b[1]-a[1])
            if abs(d)<1e-9: continue
            X,Yg=np.meshgrid(xs[i0:i1+1],ys[j0:j1+1]); u=((X-a[0])*(c[1]-a[1])-(c[0]-a[0])*(Yg-a[1]))/d; v=((b[0]-a[0])*(Yg-a[1])-(X-a[0])*(b[1]-a[1]))/d
            m=(u>=-1e-7)&(v>=-1e-7)&(u+v<=1+1e-7); z=a[2]+u*(b[2]-a[2])+v*(c[2]-a[2]); s=Z[j0:j1+1,i0:i1+1]; s[m]=np.fmin(s[m],z[m])
        out.append(Z)
    return np.nanmean(out,0) if np.isfinite(out[0]).any() else out[0]
class Field:
    """how far (mm, + is forward) the surface moves at |x|, y, z"""
    def __init__(s,V,F):
        import warnings; warnings.simplefilter('ignore')
        s.xs=np.arange(0,186.,3.); s.ys=np.arange(840.,1201.,3.); raw=height(V*1000,F,s.xs,s.ys); Z=blur(blur(raw,2.,0),1.6,1); s.raw=raw; ys=s.ys
        cols=[];xk=[]
        for x,t in TARGET.items():
            k=[(y,v) for y,v in zip(Y,t) if v is not None]; now=Z[:,int(round(x/3))]; ky=np.array([a for a,_ in k],float); d=np.array([v for _,v in k])-np.interp(ky,ys,now); g=np.isfinite(d); col=spline(ky[g],d[g],ys)
            if x==120: col=np.where(ys>1080,np.interp(1080,ys,col),col)
            cols.append(col); xk.append(x)
        k=sorted(SHIFT_150.items()); cols.append(np.interp(ys,[a for a,_ in k],[b for _,b in k],left=0,right=0)); xk.append(150); cols.append(np.zeros(len(ys))); xk.append(186)
        # the middle line, and a column at 15 mm that lies 78% of the way from the middle line to the 30 mm column, as in the source mesh
        Zs=blur(blur(raw,2.,0),1.,1); near=lambda i,t:spline(Y,np.array(t,float)-np.interp(Y[::-1],ys,Zs[:,i])[::-1],ys); mid=np.array(MID,float); c0,c15=near(0,mid),near(5,mid+SIDE*(np.array(TARGET[30])-mid))
        xk=[-30,-15,0,15]+xk; cols=[cols[0],c15,c0,c15]+cols; D=spline(xk,np.array(cols),s.xs).T; full=np.c_[D[:,:0:-1],D]; s.D=blur(blur(full,2.5,0),1.3,1)[:,len(s.xs)-1:]
    def sample(s,D,P):
        ax=np.abs(P[:,0])*1000; y=P[:,1]*1000; gi=np.clip(ax/3,0,len(s.xs)-1.001); gj=np.clip((y-s.ys[0])/3,0,len(s.ys)-1.001); i=gi.astype(int); j=gj.astype(int); u=gi-i; v=gj-j; return (D[j,i]*(1-u)+D[j,i+1]*u)*(1-v)+(D[j+1,i]*(1-u)+D[j+1,i+1]*u)*v
    def __call__(s,P):
        y=P[:,1]*1000; z=P[:,2]*1000; d=s.sample(s.D,P)
        return d*ss((y-FOLD[0])/(FOLD[1]-FOLD[0]))*ss((TOP[1]-y)/(TOP[1]-TOP[0]))*ss((FRONT[1]-z)/(FRONT[1]-FRONT[0]))
def gnorm(V,F,w=None):
    fn=np.cross(V[F[:,1]]-V[F[:,0]],V[F[:,2]]-V[F[:,0]]); w=np.arange(len(V)) if w is None else w; n=np.zeros((w.max()+1,3))
    for i in range(3): np.add.at(n,w[F[:,i]],fn)
    return (n/np.maximum(np.linalg.norm(n,axis=1,keepdims=True),1e-15))[w]
def turn(a,b,v):
    """apply the smallest rotation that takes a to b, to v"""
    c=np.cross(a,b); k=(a*b).sum(1,keepdims=True); return v+np.cross(c,v)+np.cross(c,np.cross(c,v))/np.maximum(1+k,1e-6)
unit=lambda n:n/np.maximum(np.linalg.norm(n,axis=1,keepdims=True),1e-15)
def flips(A,B,F):
    f=lambda V:np.cross(V[F[:,1]]-V[F[:,0]],V[F[:,2]]-V[F[:,0]]); return int(((f(A)*f(B)).sum(1)<0).sum())
def build():
    a=np.load(IN_B); u=np.load(IN_U); c=np.load(IN_C); rig=np.load(V2/'phase4_rig_zones.npz'); nb={k:a[k] for k in a.files}; nu={k:u[k] for k in u.files}; rep={}
    B0=a['bind0_v'].astype(float); f=Field(B0,a['faces0'])
    for l in '01':
        V=a[f'bind{l}_v'].astype(float); F=a[f'faces{l}']; N=a[f'bind{l}_n'].astype(float); lock=(np.abs(c[f'delta_chest_supported_lod{l}']).max(1)>0)|(np.abs(c[f'delta_chest_compressed_lod{l}']).max(1)>0)
        pin=lock|(V[:,1]>=1.18)|(V[:,2]>=.015)|(np.abs(V[:,0])>ARMS); d=np.where(pin,0,f(V)); X=V.copy(); X[:,2]+=d/1000; M=turn(gnorm(V,F),gnorm(X,F),N); g0,g1=gnorm(V,F),gnorm(X,F); ch=np.abs(g1-g0).max(1)>1e-7
        nb[f'bind{l}_v']=np.where(pin[:,None],a[f'bind{l}_v'],X.astype(np.float32)); nb[f'bind{l}_n']=np.where(ch[:,None],unit(M),N).astype(np.float32); X=nb[f'bind{l}_v'].astype(float)
        mv=np.linalg.norm(X-V,axis=1)*1000; rep[f'body_lod{l}']=dict(flips=flips(V,X,F),max_move_mm=mv.max().round(3),moved=int((mv>1e-4).sum()),bra_mm=mv[V[:,1]>=1.18].max(),front_mm=mv[V[:,2]>=.015].max(),chest_mm=mv[lock].max(),below_fold_mm=mv[V[:,1]<.858].max(),arms_mm=mv[np.abs(V[:,0])>ARMS].max())
        if l=='0': g=GF.Fold(X,F,height,blur,spline)
        W=g(X); W=np.where((np.abs(W-X).max(1)>1e-7)[:,None],W,X); M=turn(gnorm(X,F),gnorm(W,F),nb[f'bind{l}_n'].astype(float)); ch=np.abs(gnorm(W,F)-gnorm(X,F)).max(1)>1e-7; mv=np.linalg.norm(W-X,axis=1)*1000; hi,lo=GF.stretch(X,W,F)
        nb[f'bind{l}_v']=W.astype(np.float32); nb[f'bind{l}_n']=np.where(ch[:,None],unit(M),nb[f'bind{l}_n']).astype(np.float32)
        if l=='1': nb['bind1_n']=GF.even_normals(W,nb['bind1_n'].astype(float),nb['bind0_v'].astype(float),nb['bind0_n'].astype(float)).astype(np.float32)
        nb[f'glb_idx{l}']=rig[f'female_glb_idx{l}']; nb[f'glb_w{l}']=GF.share_pelvis(W,rig[f'female_glb_idx{l}'],rig[f'female_glb_w{l}'],rig['glb_bones'])
        rep[f'fold_lod{l}']=dict(flips=flips(X,W,F),max_move_mm=mv.max().round(3),moved=int((mv>1e-4).sum()),above_mm=mv[X[:,1]>GF.TOP/1000].max(),below_mm=mv[X[:,1]<GF.BOTTOM/1000].max(),front_mm=mv[X[:,2]>=.015].max(),arms_mm=mv[np.abs(X[:,0])>ARMS].max(),stretch_max=hi.max().round(2),squeeze_min=lo.min().round(2))
    # the shapes before the kneecaps stay in the file, because the normal map needs the difference
    nb['plain_knee0_v'],nb['plain_knee1_v'],nb['plain_knee1_n']=nb['bind0_v'],nb['bind1_v'],nb['bind1_n']; ks=knees(nb)
    for l in '01':
        V=nb[f'bind{l}_v'].astype(float); F=a[f'faces{l}']; W=V
        for k in ks: W=k.move(W,k.step if l=='0' else k.coarse)
        W=np.where((np.abs(W-V).max(1)>1e-7)[:,None],W,V); g0,g1=gnorm(V,F),gnorm(W,F); ch=np.abs(g1-g0).max(1)>1e-7; mv=np.linalg.norm(W-V,axis=1)*1000; M=turn(g0,g1,nb[f'bind{l}_n'].astype(float))
        nb[f'bind{l}_v']=W.astype(np.float32); nb[f'bind{l}_n']=np.where(ch[:,None],unit(M),nb[f'bind{l}_n']).astype(np.float32); rep[f'knee_lod{l}']=dict(flips=flips(V,W,F),max_move_mm=mv.max().round(3),moved=int((mv>1e-4).sum()),lowest_mm=(V[mv>1e-4,1].min()*1000).round(1),highest_mm=(V[mv>1e-4,1].max()*1000).round(1))
    for l in '01': rep[f'briefs_lod{l}']=dress(nb,nu,u,a[f'faces{l}'].astype(int),l)
    np.savez(OUT_B,**nb); np.savez(OUT_U,**nu); return rep
def dress(nb,nu,u,F,l):
    """put the new briefs in the place of the old shorts; the bra keeps every number"""
    c,rep=BR.make(nb[f'bind{l}_v'].astype(float),F,nb[f'glb_idx{l}'].astype(int),nb[f'glb_w{l}'].astype(float),l=='0'); t=lambda s:u[f'lod{l}_{s}']; pid=t('piece_id'); bra=pid==2; n=len(c['V']); at=np.cumsum(bra)-1+n; T=t('T')
    for k in ('V','N','UV','J','W','prov_a','prov_b','prov_t'): nu[f'lod{l}_{k}']=np.concatenate([c[k].astype(t(k).dtype),t(k)[bra]])
    nu[f'lod{l}_T']=np.concatenate([c['T'],at[T[bra[T].all(1)]]]).astype(T.dtype); nu[f'lod{l}_piece_id']=np.r_[np.ones(n,pid.dtype),pid[bra]]
    under_bra=~t('keep_body_faces')&(nb[f'bind{l}_v'][F].mean(1)[:,1]>1.1); nu[f'lod{l}_keep_body_faces']=c['keep']&~under_bra; return rep
def knees(b):
    rig=np.load(V2/'phase4_rig_zones.npz'); at={str(n).lower():p for n,p in zip(rig['glb_bones'],rig['female_kotor_pos'])}
    return [KC.Knee(b['plain_knee0_v'].astype(float),at[s+'shin_g'],k) for s,k in (('l',1),('r',-1))]
def bake():
    """bake the skin normal map and the contact shading again for the new shape; no pixel outside the back and butt changes"""
    A3.OUT_BIND=OUT_B; A3.OUT_SKIN=OUT_S
    with tempfile.TemporaryDirectory(prefix='low_back_bake_') as t: rep=A3.bake_clean_4k_posterior_maps(Path(t))
    return dict(posterior=rep,knee_texels=bake_knees())
def bake_knees():
    """put the relief of the kneecaps into the normal map; the file is written anew, because it can be a hard link"""
    from PIL import Image; Image.MAX_IMAGE_PIXELS=None; b=np.load(OUT_B); m=np.load(V2.parents[1]/'mhr_v122/lod1.npz'); p=OUT_S/'female_normal_dx_rgba_4k.png'; old=np.asarray(Image.open(p))
    new=KC.paint(old,knees(b),(b['plain_knee1_v'].astype(float),b['plain_knee1_n'].astype(float)),(b['bind1_v'].astype(float),b['bind1_n'].astype(float)),b['faces1'],m['texcoords'],m['texcoord_faces'])
    t=p.with_suffix('.new.png'); Image.fromarray(new).save(t,compress_level=3); t.replace(p); return int((new!=old).any(-1).sum())
if __name__=='__main__':
    print(json.dumps(build(),indent=1,default=float))
    if '--shape-only' not in sys.argv: print(json.dumps(bake(),indent=1,default=float))
