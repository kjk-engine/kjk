"""Blender Cycles portrait checks for the fitted hair."""
import json
from pathlib import Path
import sys

import bpy
import numpy as np
from mathutils import Matrix, Vector

args = sys.argv[sys.argv.index('--')+1:]
folder = Path(args[0])
name = folder.name
base = folder.parent / '_fit' / name
base.mkdir(exist_ok=True, parents=True)
meta = json.loads((folder/'hair.json').read_text(encoding='utf8'))
source = folder.parent/'_fit'/meta['head']
female = meta['gender']=='female'
texture = folder.parent.parent / 'textures'
shared = texture / 'shared'
skin = texture / (name if (texture/name/'face_color.png').exists() else 'mpfbf' if female else 'mpfbm')
lod = 'lod1' in args
dest = base / args[1]
dest.mkdir(parents=True, exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.engine = 'CYCLES'
pref = bpy.context.preferences.addons['cycles'].preferences
pref.compute_device_type = 'OPTIX'
pref.get_devices()
if any(d.type=='OPTIX' for d in pref.devices):
    for d in pref.devices:
        d.use = d.type=='OPTIX'
    scene.cycles.device = 'GPU'
scene.cycles.samples = int(args[3])
scene.cycles.max_bounces = 3
scene.cycles.transparent_max_bounces = 28
scene.cycles.use_denoising = True
scene.cycles.use_adaptive_sampling = False
scene.cycles.seed = 13
scene.render.resolution_x = scene.render.resolution_y = int(args[2])
scene.render.resolution_percentage = 100
scene.render.image_settings.file_format = 'PNG'
scene.render.image_settings.color_mode = 'RGB'
scene.render.use_persistent_data = True
scene.render.threads_mode = 'FIXED'
scene.render.threads = 6
scene.render.film_transparent = False
scene.world = bpy.data.worlds.new('Studio')
scene.world.color = (.055,.064,.08)
scene.view_settings.view_transform = 'AgX'
scene.view_settings.look = 'AgX - Medium High Contrast'


def material(label, color=None, alpha=False, roughness=.56, shine=.28):
    mat = bpy.data.materials.new(label)
    mat.use_nodes = True
    tree = mat.node_tree
    bs = tree.nodes.get('Principled BSDF')
    bs.inputs['Roughness'].default_value = roughness
    bs.inputs['Specular IOR Level'].default_value = shine
    def load(path, data=False):
        im = bpy.data.images.load(str(path), check_existing=True)
        im.alpha_mode = 'CHANNEL_PACKED'
        if data:
            im.colorspace_settings.name = 'Non-Color'
        tex = tree.nodes.new('ShaderNodeTexImage')
        tex.image = im
        tex.extension = 'EXTEND'
        return tex
    if color:
        img = load(color)
        col = img.outputs['Color']
        if label == 'hair':
            mix = tree.nodes.new('ShaderNodeMixRGB')
            mix.blend_type = 'MULTIPLY'
            mix.inputs[0].default_value = 1
            mix.inputs[2].default_value = (.20,.18,.16,1) if name.startswith('afro') else (.24,.205,.195,1)
            tree.links.new(col, mix.inputs[1])
            col = mix.outputs[0]
            bs.inputs['Anisotropic'].default_value = .63
            tangent = tree.nodes.new('ShaderNodeTangent')
            tangent.direction_type = 'UV_MAP'
            tree.links.new(tangent.outputs[0], bs.inputs['Tangent'])
            bs.inputs['Anisotropic Rotation'].default_value = 0
            rough = tree.nodes.new('ShaderNodeSeparateColor')
            tree.links.new(load(folder/'hair_rm.png',True).outputs[0],rough.inputs[0])
            tree.links.new(rough.outputs[0],bs.inputs['Roughness'])
            tex = load(folder/'hair_n.png',True)
            bump = tree.nodes.new('ShaderNodeNormalMap')
            bump.inputs['Strength'].default_value = .40
            tree.links.new(tex.outputs['Color'], bump.inputs['Color'])
            if not name.startswith('afro'):
                tree.links.new(bump.outputs[0], bs.inputs['Normal'])
        if label == 'face':
            if (folder/'scalp_hair.png').exists():
                mix = tree.nodes.new('ShaderNodeMixRGB')
                tree.links.new(load(folder/'scalp_hair.png',True).outputs[0], mix.inputs[0])
                tree.links.new(col, mix.inputs[1])
                if meta.get('scalp_only'):
                    tree.links.new(load(folder/'hair.png').outputs[0],mix.inputs[2])
                else:
                    mix.inputs[2].default_value = (.024,.011,.006,1)
                col = mix.outputs[0]
            bs.inputs['Subsurface Weight'].default_value = .065
            bs.inputs['Subsurface Scale'].default_value = .002
            bump = tree.nodes.new('ShaderNodeNormalMap')
            bump.inputs['Strength'].default_value = .4
            tree.links.new(load(skin/'face_normal.png',True).outputs[0], bump.inputs['Color'])
            tree.links.new(bump.outputs[0],bs.inputs['Normal'])
        tree.links.new(col, bs.inputs['Base Color'])
        if alpha:
            tree.links.new(img.outputs['Alpha'], bs.inputs['Alpha'])
    else:
        bs.inputs['Base Color'].default_value = (.74,.43,.14,1)
        bs.inputs['Metallic'].default_value = .88
    return mat


def mesh(name, data, mat, trim=None):
    v, f, uv = data['v'], data['f'], data['uv']
    if trim is not None:
        f = f[trim]
    geo = bpy.data.meshes.new(name)
    geo.from_pydata(v.tolist(), [], f.tolist())
    geo.update()
    geo.uv_layers.new().data.foreach_set('uv', uv[f].astype(np.float32).reshape(-1))
    geo.polygons.foreach_set('use_smooth', np.ones(len(f),bool))
    if name != 'gold' and 'n' in data and data['n'].ndim == 2:
        geo.normals_split_custom_set_from_vertices(data['n'].tolist())
    obj = bpy.data.objects.new(name, geo)
    scene.collection.objects.link(obj)
    obj.data.materials.append(mat)


for key, tex, alpha, rough, shine in [
        ('face',skin/'face_color.png',False,.53,.27),
        ('eyes',shared/('eye_blue_grey_color.png' if female else 'eye_hazel_color.png'),False,.14,.56),
        ('brow',shared/('brow_straight_dark.png' if female else 'brow_male.png'),True,.61,.18),
        ('lash',shared/('lash_long_dark.png' if female else 'lash_short.png'),True,.63,.16),
        ('teeth',shared/'teeth_color.png',False,.5,.3)]:
    data = np.load(source/('hd_'+key+'.npz'),allow_pickle=True)
    mesh(key,data,material(key,tex,alpha,rough,shine))
if not meta.get('scalp_only'):
    data = np.load(folder/('hair_lod1.npz' if lod else 'hair.npz'))
    mesh('hair',data,material('hair',folder/'hair.png',True,.57,.13),data['part']!=2)
    if (data['part']==2).any():
        mesh('gold',data,material('gold',None,False,.29,.45),data['part']==2)
eye = np.load(source/'body.npz')['eyes'].mean(0)
center = Vector((0,eye[1]+.006,eye[2]-.073))


def light(name, offset, watts, size, color):
    src = bpy.data.lights.new(name,'AREA')
    src.energy = watts
    src.shape = 'DISK'
    src.size = size
    src.color = color
    obj = bpy.data.objects.new(name,src)
    scene.collection.objects.link(obj)
    obj.location = center+Vector(offset)
    obj.rotation_euler = (-Vector(offset)).to_track_quat('-Z','Y').to_euler()


light('Key',(-.48,.57,.53),10,.56,(1,.924,.85))
light('Fill',(.58,.14,.39),4,.6,(.86,.94,1))
light('Edge',(.21,.36,-.62),6,.57,(1,.945,.88))
light('Bounce',(-.44,-.06,-.46),3,.58,(.79,.88,1))
cam = bpy.data.cameras.new('Portrait')
scene.camera = ob = bpy.data.objects.new('Portrait',cam)
scene.collection.objects.link(ob)
cam.lens = 88
cam.clip_start = .01
for view, angle, elevation in [('front',0,0),('right',-26,1),('left',32,1),('side_r',-90,0),
                                ('side_l',90,0),('back',180,4),('top',0,89.9),('detail',-21,16),
                                ('length',-146,0)]:
    if 'all' not in args and view not in args:
        continue
    a,e = np.radians([angle,elevation])
    offset = Vector((np.sin(a)*np.cos(e),np.sin(e),np.cos(a)*np.cos(e)))
    target = center.copy()
    scale = .347 if name.startswith("afro") else .32
    if view == 'detail':
        scale = .157
        target += Vector((-.012,.048,.077))
    elif view == 'length':
        target += Vector((0,-.116,-.032))
        scale = .55
        if name=='braid_female':
            scale = .595
            target.y -= .018
        if name=='long_female':
            scale = .75
            target.y -= .085
        elif name not in ('bastila','braid_female','ponytail_female'):
            scale = .36
            target.y += .093
            target.z += .032
    ob.location = target+offset*scale*cam.lens/36
    right = Vector((np.cos(a),0,-np.sin(a)))
    ob.rotation_euler = Matrix([right,offset.cross(right),offset]).transposed().to_euler()
    scene.render.filepath = str(dest/(view+'.png'))
    bpy.ops.render.render(write_still=True)
