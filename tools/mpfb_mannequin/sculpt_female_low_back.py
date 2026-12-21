"""Reshape the lower back and butt of the female base body, refit the briefs, and bake the matching skin maps.

  python sculpt_female_low_back.py               shape, briefs and skin maps
  python sculpt_female_low_back.py --shape-only  shape and briefs only

The lower back now goes down from the bra with a gentle hollow, and the butt starts at the waistband.
Before this step the back ran outward in one straight slope from the bra to the waistband.

Reads (in work_mpfb/mhr_body_killtest/v2):
  - female_stage_a_bind.npz, female_chest_morphs_bind.npz
  - underwear/female_mhr_underwear_stage_a.npz
  - skin_4k/female_v3 (through the bake in sculpt_female_posterior_a3.py)
Writes:
  - female_low_back_bind.npz
  - underwear/female_mhr_underwear_low_back.npz
  - skin_4k/female_v3_low_back/
The exporter uses the three outputs together, or none of them.

The chest, the front, the bra, the arms and everything below the butt fold keep their exact positions.
Export both bodies afterwards. The male body uses the female shape for its gender slider.
"""
import json,sys,tempfile
from pathlib import Path
import numpy as np
sys.dont_write_bytecode=True; sys.path.insert(0,str(Path(__file__).resolve().parent))
import sculpt_female_posterior_a3 as A3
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
SPAN=[0,.35,.55,.70,.75,.75]  # share of the middle groove the cloth spans, at 870, 900, 940, 965, 985 and 1010 mm
SIDE=.78; CUFF=.0016; FOLD=(858.0,884.0); TOP=(1150.0,1179.0); FRONT=(-25.0,14.0)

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
def bridge(f,B1,F):
    """how far (mm) elastic cloth stands off the middle groove, on the grid of the field: a share of the depth below the line from cheek to cheek"""
    Z=blur(height(B1*1000,F,f.xs,f.ys),1.5,0); n=11; peak=np.nanmin(np.where(np.isfinite(Z[:,:n]),Z[:,:n],np.inf),1); far=np.array([int(np.nanargmin(np.where(np.isfinite(r),r,np.inf))) if np.isfinite(r).any() else 0 for r in Z[:,:n]])
    G=np.where(np.arange(len(f.xs))[None]<far[:,None],np.nan_to_num(Z-peak[:,None]),0); G=np.clip(G,0,None); y=f.ys; share=np.interp(y,[870,900,940,965,985,1010],SPAN)
    return -blur(blur(G*share[:,None],2.5,0),1.2,1)
def cloth(V,N,T,pid,pa,pb,pt,B0,B1,F,f,G):
    """shift the briefs by the same field as the skin under them, and let the cloth span the middle groove"""
    w=np.unique(np.round(V*1e5).astype(np.int64),axis=0,return_inverse=True)[1].ravel(); nw=w.max()+1; br=pid==1; t=pt[:,None]; back=br&(V[:,2]<.015)
    N0,N1=gnorm(B0,F),gnorm(B1,F); an=lambda X:X[pa]*(1-t)+X[pb]*t; A0,A1=an(B0),an(B1); n0,n1=unit(an(N0)),unit(an(N1))
    P=np.c_[V[:,:2],np.minimum(A0[:,2],.0149)]; d=f(P); near=np.nonzero(back&(np.abs(V[:,0])<.05)&(V[:,2]<-.04))[0]; q=V[near,:2]*1000; q[:,0]=np.abs(q[:,0])
    k=np.exp(-.5*((q[:,None]-q[None])**2).sum(2)/6**2); have=k@((A0-V)[near,2]*1000)/k.sum(1)-2.6; push=np.maximum(0,-f.sample(G,P[near])-np.maximum(have,0)); d[near]-=(k@push/k.sum(1))*ss((50-q[:,0])/15); U=V.copy(); U[back,2]+=d[back]/1000
    cnt=np.bincount(w,minlength=nw)[:,None]; mean=lambda X:np.stack([np.bincount(w,X[:,i],nw) for i in range(3)],1)/cnt
    E=np.unique(np.sort(np.concatenate([w[T[:,[0,1]]],w[T[:,[1,2]]],w[T[:,[2,0]]]]),1),axis=0); E=E[E[:,0]!=E[:,1]]; deg=np.maximum(np.bincount(E.ravel(),minlength=nw),1)[:,None]
    def avg(X): o=np.zeros_like(X); np.add.at(o,E[:,0],X[E[:,1]]); np.add.at(o,E[:,1],X[E[:,0]]); return o/deg
    # never closer to the skin than before, or than 2.3 mm
    gap=lambda X,A,n:((X-A)*n).sum(1); need=np.where(back,np.maximum(0,np.minimum(gap(V,A0,n0),.0023)-gap(U,A1,n1)),0); nd=np.zeros(nw); np.maximum.at(nd,w,need); nn=mean(n1)
    for _ in range(4): nd=np.maximum(nd,.5*nd+.5*avg(nd[:,None])[:,0]); nn=.5*nn+.5*avg(nn)
    U=U+(unit(nn)*nd[:,None])[w]*back[:,None]
    # the back of the leg openings sits only 1 mm off the skin, and at medium detail skin came through there: lift it a little
    U=U+unit(nn)[w]*(CUFF*ss((850-V[:,1]*1000)/35)*ss((8-V[:,2]*1000)/25)*back)[:,None]
    # a needle thin hem triangle can fold when its middle corner leaves the line between the other two: put that corner back
    for _ in range(6):
        g=lambda X:np.cross(X[T[:,1]]-X[T[:,0]],X[T[:,2]]-X[T[:,0]]); bad=np.nonzero((g(V)*g(U)).sum(1)<1e-13)[0]; bad=[k for k in bad if back[T[k]].any() and (np.abs(U-V)[T[k]].max()>0)]
        if not len(bad): break
        for k in bad:
            q=T[k]; L=[np.linalg.norm(V[q[(e+1)%3]]-V[q[(e+2)%3]]) for e in range(3)]; e=int(np.argmax(L)); m,a,b=q[e],q[(e+1)%3],q[(e+2)%3]; s=np.clip(((V[m]-V[a])@(V[b]-V[a]))/L[e]**2,0,1); D=U-V; U[w==w[m]]=(V+(1-s)*D[a]+s*D[b])[w==w[m]]
    M=turn(gnorm(V,T,w),gnorm(U,T,w),N); M=np.where((np.abs(U-V).max(1)>0)[:,None],unit(M),N); return U,M,gap(V,A0,n0),gap(U,A1,n1)
def build():
    a=np.load(IN_B); u=np.load(IN_U); c=np.load(IN_C); nb={k:a[k] for k in a.files}; nu={k:u[k] for k in u.files}; rep={}
    B0=a['bind0_v'].astype(float); f=Field(B0,a['faces0'])
    for l in '01':
        V=a[f'bind{l}_v'].astype(float); F=a[f'faces{l}']; N=a[f'bind{l}_n'].astype(float); lock=(np.abs(c[f'delta_chest_supported_lod{l}']).max(1)>0)|(np.abs(c[f'delta_chest_compressed_lod{l}']).max(1)>0)
        pin=lock|(V[:,1]>=1.18)|(V[:,2]>=.015)|(np.abs(V[:,0])>ARMS); d=np.where(pin,0,f(V)); X=V.copy(); X[:,2]+=d/1000; M=turn(gnorm(V,F),gnorm(X,F),N); g0,g1=gnorm(V,F),gnorm(X,F); ch=np.abs(g1-g0).max(1)>1e-7
        nb[f'bind{l}_v']=np.where(pin[:,None],a[f'bind{l}_v'],X.astype(np.float32)); nb[f'bind{l}_n']=np.where(ch[:,None],unit(M),N).astype(np.float32); X=nb[f'bind{l}_v'].astype(float)
        mv=np.linalg.norm(X-V,axis=1)*1000; r=rep[f'body_lod{l}']=dict(flips=flips(V,X,F),max_move_mm=mv.max().round(3),moved=int((mv>1e-4).sum()),bra_mm=mv[V[:,1]>=1.18].max(),front_mm=mv[V[:,2]>=.015].max(),chest_mm=mv[lock].max(),below_fold_mm=mv[V[:,1]<.858].max(),arms_mm=mv[np.abs(V[:,0])>ARMS].max())
        if l=='0': G=bridge(f,X,F)
        t=lambda s:u[f'lod{l}_{s}']; U,UN,g0,g1=cloth(t('V').astype(float),t('N').astype(float),t('T'),t('piece_id'),t('prov_a'),t('prov_b'),t('prov_t').astype(float),V,X,F,f,G)
        nu[f'lod{l}_V']=U.astype(np.float32); nu[f'lod{l}_N']=UN.astype(np.float32); br=t('piece_id')==1; mu=np.linalg.norm(nu[f'lod{l}_V'].astype(float)-t('V'),axis=1)*1000
        rep[f'cloth_lod{l}']=dict(flips=flips(t('V').astype(float),U,t('T')),max_move_mm=mu.max().round(3),bra_mm=mu[~br].max(),front_mm=mu[t('V')[:,2]>=.015].max(),gap_min_mm=[(g[br].min()*1000).round(3) for g in (g0,g1)],gap_p5_mm=[np.percentile(g[br]*1000,5).round(3) for g in (g0,g1)],below_zero=[int((g[br]<0).sum()) for g in (g0,g1)])
    np.savez(OUT_B,**nb); np.savez(OUT_U,**nu); return rep,f
def bake():
    """bake the skin normal map and the contact shading again for the new shape; no pixel outside the back and butt changes"""
    A3.OUT_BIND=OUT_B; A3.OUT_SKIN=OUT_S
    with tempfile.TemporaryDirectory(prefix='low_back_bake_') as t: return A3.bake_clean_4k_posterior_maps(Path(t))
if __name__=='__main__':
    print(json.dumps(build()[0],indent=1,default=float))
    if '--shape-only' not in sys.argv: print(json.dumps(bake(),indent=1,default=float))
