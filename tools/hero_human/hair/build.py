"""Build the mesh, maps and Cycles contact sheet for one hairstyle."""
import argparse
import json
from pathlib import Path
import subprocess

import numpy as np
from PIL import Image

import mesh
from mesh import Hair, ROOT, c

BLENDER = Path('C:/Program Files/Blender Foundation/Blender 5.2/blender.exe')
VIEWS = ['right','front','left','side_r','back','side_l','top','detail','length']


def sheet(name, run='final'):
    folder = ROOT / '_fit' / name / run
    images = [Image.open(folder/(key+'.png')).convert('RGB') for key in VIEWS]
    size = images[0].width
    preview = Image.new('RGB',(size*3+12, size*3+12),(24,24,24))
    for j,im in enumerate(images):
        preview.paste(im, (j%3*(size+6), j//3*(size+6)))
    preview.save(ROOT/name/'sheet.png')
    if name == 'bastila':
        ref = Image.open(c.WORK/'hero_eval/refs/bastila_target.png').crop((62,0,792,730))
        pair = Image.new('RGB',(2*size,size))
        pair.paste(ref.resize((size,size),Image.Resampling.LANCZOS))
        pair.paste(images[0],(size,0))
        pair.save(folder/'comparison.png')


def validate(name, base):
    folder = ROOT/name
    meta = json.loads((folder/'hair.json').read_text(encoding='utf8'))
    h = Hair(name,meta['gender'],base,[0,np.load(base/'body.npz')['eyes'][:,1].mean()*1000,0])
    report = {}
    near = None
    for level in ['hair','hair_lod1']:
        d = dict(np.load(folder/(level+'.npz')))
        v = d['v'].astype(float)*1000-h.origin
        f = d['f']
        assert np.isfinite(v).all() and f.min() == 0 and f.max()<len(v)
        assert np.allclose(np.linalg.norm(d['n'],axis=1),1,atol=1.e-5)
        for key in ['strand','depth','uv','swing']:
            assert len(d[key])==len(v) and d[key].min()>=0 and d[key].max()<=1
        assert len(d['part'])==len(f) and set(d['part'])<={0,1,2}
        loose = f[d['part']==1]
        assert (d['uv'][loose,0]>=.8).all()
        if near is None:
            near = d
            assert len(f)<=45000 and len(loose)<=12000
        else:
            assert len(f)<12000
            full = folder/'hair_full.npz'
            original = {tuple(p) for p in (np.load(full) if full.exists() else near)['uv']}
            # The far version of the buzz cut is planted anew, and the others are the full version with fewer triangles.
            assert name.startswith('buzz') or all(tuple(p) in original for p in d['uv'])
        a,b,d0 = v[f].transpose(1,0,2)
        assert np.linalg.norm(np.cross(a-b,a-d0),axis=1).min()>1e-6
        metrics = {'triangles':len(f)}
        for label,points in [('vertices',v), ('samples',np.concatenate([(a+b+d0)/3,(a+b)/2,(b+d0)/2,(d0+a)/2]))]:
            for body, tag in [(False,'head'),(True,'body')]:
                test = points[points[:,1]<-95 if body else points[:,1]>-162]
                if not len(test):
                    continue
                distance = min(h.depth(chunk,body)[0].min() for chunk in np.array_split(test,1+len(test)//10000))
                metrics[f'{tag}_{label}_mm'] = round(float(distance),4)
                assert distance >= 0, (tag,level,distance)
        metrics['nearest_eye_center_mm'] = float(np.linalg.norm(v[:,None]-h.eyes,axis=2).min())
        assert metrics['nearest_eye_center_mm']>17
        report[level] = metrics
    print(report)
    (folder/'checks.json').write_text(json.dumps(report,indent=2)+'\n',encoding='utf8')


# The colour of Bastila's hair, measured from her target picture. The other styles are a neutral brown that Studio colours.
TINTS = {'bastila': (.803,.737,.640)}
# How much the small locks differ in brightness and shine (`strands.make`). Her hair has clear dark and light streaks.
STREAKS = {'bastila': 1.}


def pictures(folder):
    """Paints the pictures of the strands or the curls."""
    if folder.name.startswith('afro'):
        import curls
        curls.make(folder)
    elif folder.name.startswith('buzz'):
        import buzz
        buzz.pictures(folder)
    else:
        import strands
        strands.make(folder, TINTS.get(folder.name,(1.,1.,1.)), streak=STREAKS.get(folder.name,0.))


def separate(folder):
    """Gives the folder its own files again.

    The hair under hats shares these pictures through hard links. Writing into a shared file would change the hat's hair too,
    and its mesh still fits the old picture. That hair changes only when `fitting/hair_under.py` makes it again.
    """
    for file in folder.iterdir():
        if file.is_file() and file.stat().st_nlink>1:
            data = file.read_bytes()
            file.unlink()
            file.write_bytes(data)


def build(name, refresh=True, images=True):
    folder = ROOT/name
    folder.mkdir(exist_ok=True,parents=True)
    separate(folder)
    # The reduction of the triangles looks at the picture of the strands.
    if refresh or not (folder/'hair.png').exists():
        pictures(folder)
    if name in ('buzz','buzz_female'):
        import buzz
        buzz.build(name, refresh)
    elif name in ('afro','afro_female'):
        import coils
        coils.build(name, refresh)
    elif name == 'bastila':
        import bastila
        bastila.build(refresh)
    elif name in ('ponytail_female','braid_female'):
        import tied
        tied.build(name, refresh)
    elif name == 'pixie_female':
        import pixie
        pixie.build(name, refresh)
    elif name in ('bob_female','long_female'):
        import loose
        loose.build(name, refresh)
    else:
        import cuts
        cuts.build(name, refresh)
    data = json.loads((folder/'hair.json').read_text(encoding='utf8'))
    if not data.get('scalp_only'):
        validate(name, ROOT/'_fit'/data['head'])
    if images:
        subprocess.run([str(BLENDER),'--background','--factory-startup','--python-exit-code','1',
                        '--python',str(Path(__file__).with_name('render.py')),'--',
                        str(folder),'final','896','48','all'],check=True)
        sheet(name)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('style')
    parser.add_argument('--cached',action='store_true',help='Reuse the cached head and the texture sheet.')
    parser.add_argument('--no-render',action='store_true')
    parser.add_argument('--count',type=int,default=mesh.COUNT,help='At most this many triangles. 0 keeps all of them.')
    args = parser.parse_args()
    mesh.COUNT = args.count
    build(args.style,not args.cached,not args.no_render)
