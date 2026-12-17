"""A reader for KOTOR's binary MDL and MDX model files (PC, KOTOR 1 and KOTOR 2).

It reads everything the character remaster checks: the model header, the
node tree in file order, each node's rest transform from its header and its
controllers, every mesh's vertex data from the MDX file, the bone map and bind
pose of each skin, the springs of each dangly mesh, and the animations.

All offsets inside an MDL file count from byte 12, where the model data starts.
The layout follows the community documentation of the format. This module is
written for kjk and is MIT licensed like the rest of the repository.
"""

from __future__ import annotations

import math
import struct
from dataclasses import dataclass, field
from pathlib import Path

MDL_BASE = 12

NODE_HEADER = 0x0001
NODE_LIGHT = 0x0002
NODE_EMITTER = 0x0004
NODE_CAMERA = 0x0008
NODE_REFERENCE = 0x0010
NODE_MESH = 0x0020
NODE_SKIN = 0x0040
NODE_ANIM = 0x0080
NODE_DANGLY = 0x0100
NODE_AABB = 0x0200
NODE_SABER = 0x0800

MDX_VERTEX = 0x0001
MDX_UV1 = 0x0002
MDX_UV2 = 0x0004
MDX_UV3 = 0x0008
MDX_UV4 = 0x0010
MDX_NORMAL = 0x0020
MDX_COLOR = 0x0040
MDX_TANGENT1 = 0x0080
MDX_TANGENT2 = 0x0100
MDX_TANGENT3 = 0x0200
MDX_TANGENT4 = 0x0400

CTRL_POSITION = 8
CTRL_ORIENTATION = 20
CTRL_SCALE = 36
CTRL_BEZIER = 0x10

MODEL_FP1_K1_PC = 4273776
MODEL_FP1_K2_PC = 4285200

CLASSIFICATIONS = {
    0x00: "other",
    0x01: "effect",
    0x02: "tile",
    0x04: "character",
    0x08: "door",
    0x10: "lightsaber",
    0x20: "placeable",
    0x40: "flyer",
}


def node_kind(flags: int) -> str:
    """A short name for a node's type, from its type flags."""
    if flags & NODE_SABER:
        return "saber"
    if flags & NODE_AABB:
        return "aabb"
    if flags & NODE_DANGLY:
        return "dangly"
    if flags & NODE_SKIN:
        return "skin"
    if flags & NODE_MESH:
        return "mesh"
    if flags & NODE_REFERENCE:
        return "reference"
    if flags & NODE_EMITTER:
        return "emitter"
    if flags & NODE_LIGHT:
        return "light"
    return "dummy"


class _Reader:
    """Little-endian reads at absolute offsets inside a bytes object."""

    def __init__(self, data: bytes, base: int = 0):
        self.data = data
        self.base = base

    def u8(self, at: int) -> int:
        return self.data[self.base + at]

    def u16(self, at: int) -> int:
        return struct.unpack_from("<H", self.data, self.base + at)[0]

    def i16(self, at: int) -> int:
        return struct.unpack_from("<h", self.data, self.base + at)[0]

    def u32(self, at: int) -> int:
        return struct.unpack_from("<I", self.data, self.base + at)[0]

    def i32(self, at: int) -> int:
        return struct.unpack_from("<i", self.data, self.base + at)[0]

    def f32(self, at: int) -> float:
        return struct.unpack_from("<f", self.data, self.base + at)[0]

    def floats(self, at: int, count: int) -> tuple[float, ...]:
        return struct.unpack_from(f"<{count}f", self.data, self.base + at)

    def u32s(self, at: int, count: int) -> tuple[int, ...]:
        return struct.unpack_from(f"<{count}I", self.data, self.base + at)

    def text(self, at: int, size: int) -> str:
        raw = self.data[self.base + at : self.base + at + size]
        return raw.split(b"\0", 1)[0].decode("ascii", "replace")

    def cstring(self, at: int) -> str:
        start = self.base + at
        end = self.data.index(b"\0", start)
        return self.data[start:end].decode("ascii", "replace")

    def array(self, at: int) -> tuple[int, int, int]:
        """An array definition: offset, count and the second count."""
        return struct.unpack_from("<3I", self.data, self.base + at)


@dataclass
class Face:
    normal: tuple[float, float, float]
    distance: float
    material: int
    adjacent: tuple[int, int, int]
    verts: tuple[int, int, int]


@dataclass
class Mesh:
    texture1: str = ""
    texture2: str = ""
    texture3: str = ""
    texture4: str = ""
    diffuse: tuple = ()
    ambient: tuple = ()
    transparency_hint: int = 0
    bbox_min: tuple = ()
    bbox_max: tuple = ()
    radius: float = 0.0
    average: tuple = ()
    animate_uv: int = 0
    uv_direction: tuple = ()
    uv_jitter: float = 0.0
    uv_jitter_speed: float = 0.0
    mdx_stride: int = 0
    mdx_bitmap: int = 0
    mdx_offsets: dict = field(default_factory=dict)
    num_verts: int = 0
    num_textures: int = 0
    lightmapped: int = 0
    rotate_texture: int = 0
    background: int = 0
    shadow: int = 0
    beaming: int = 0
    render: int = 0
    dirt: tuple = ()
    total_area: float = 0.0
    mdx_data_offset: int = 0
    faces: list[Face] = field(default_factory=list)
    positions: list = field(default_factory=list)
    mdl_positions: list = field(default_factory=list)
    normals: list = field(default_factory=list)
    colors: list = field(default_factory=list)
    uv: dict = field(default_factory=dict)  # 1 to 4: list of (u, v)
    tangents: dict = field(default_factory=dict)  # 1 to 4: list of 9 floats
    index_count: int = 0

    @property
    def drawn(self) -> bool:
        return bool(self.render) and self.texture1.lower() not in ("", "null")


@dataclass
class Skin:
    bonemap: list[int] = field(default_factory=list)
    qbones: list = field(default_factory=list)  # (w, x, y, z) per bone
    tbones: list = field(default_factory=list)  # (x, y, z) per bone
    bone_nodes: list[int] = field(default_factory=list)  # the 16 node numbers
    weights: list = field(default_factory=list)  # 4 floats per vertex
    indices: list = field(default_factory=list)  # 4 ints per vertex, -1 for none
    bones: list[str] = field(default_factory=list)  # bone index to node name

    def links(self, vertex: int) -> list[tuple[str, float]]:
        """A vertex's bone links: the node name and weight of each bone that moves it."""
        out = []
        for index, weight in zip(self.indices[vertex], self.weights[vertex]):
            if index < 0 or weight == 0.0:
                continue
            out.append((self.bones[index] if index < len(self.bones) else f"#{index}", weight))
        return out


@dataclass
class Dangly:
    constraints: list[float] = field(default_factory=list)
    displacement: float = 0.0
    tightness: float = 0.0
    period: float = 0.0
    verts: list = field(default_factory=list)


@dataclass
class Node:
    name: str
    flags: int
    number: int
    name_index: int
    parent: str | None
    children: list[str] = field(default_factory=list)
    position: tuple = (0.0, 0.0, 0.0)
    orientation: tuple = (1.0, 0.0, 0.0, 0.0)  # (w, x, y, z) from the node header
    controllers: dict = field(default_factory=dict)  # type: list of rows [time, values...]
    extra: dict = field(default_factory=dict)  # light, emitter, reference and saber fields
    mesh: Mesh | None = None
    skin: Skin | None = None
    dangly: Dangly | None = None
    aabb_nodes: int = 0

    @property
    def kind(self) -> str:
        return node_kind(self.flags)

    @property
    def rest_position(self) -> tuple:
        """The rest position: the position controller's first row, else the header's."""
        rows = self.controllers.get(CTRL_POSITION)
        if rows:
            return tuple(rows[0][1:4])
        return tuple(self.position)

    @property
    def rest_orientation(self) -> tuple:
        """The rest rotation as (w, x, y, z): the orientation controller, else the header's."""
        rows = self.controllers.get(CTRL_ORIENTATION)
        if rows:
            x, y, z, w = rows[0][1:5]
            return (w, x, y, z)
        return tuple(self.orientation)


@dataclass
class Animation:
    name: str
    length: float
    transition: float
    root: str
    events: list
    nodes: list[Node]


@dataclass
class Model:
    path: Path
    name: str
    game: str
    fn_pointers: tuple
    classification: str
    subclassification: int
    affected_by_fog: int
    child_models: int
    supermodel: str
    animation_scale: float
    bbox_min: tuple
    bbox_max: tuple
    radius: float
    anim_root: str | None
    names: list[str]
    nodes: list[Node]
    animations: list[Animation]
    mdl_size: int
    mdx_size: int

    def node(self, name: str) -> Node:
        lowered = name.lower()
        for node in self.nodes:
            if node.name.lower() == lowered:
                return node
        raise KeyError(name)

    def by_name(self) -> dict[str, Node]:
        return {node.name.lower(): node for node in self.nodes}

    def world_rest(self) -> dict[str, tuple]:
        """Each node's rest transform in model space, as (position, rotation (w, x, y, z))."""
        out: dict[str, tuple] = {}
        by_name = self.by_name()
        for node in self.nodes:  # file order puts each parent before its children
            local_p = node.rest_position
            local_q = node.rest_orientation
            if node.parent is None:
                out[node.name.lower()] = (tuple(local_p), tuple(local_q))
                continue
            parent_p, parent_q = out[by_name[node.parent.lower()].name.lower()]
            moved = quat_rotate(parent_q, local_p)
            out[node.name.lower()] = (
                (parent_p[0] + moved[0], parent_p[1] + moved[1], parent_p[2] + moved[2]),
                quat_mul(parent_q, local_q),
            )
        return out


def quat_mul(a: tuple, b: tuple) -> tuple:
    aw, ax, ay, az = a
    bw, bx, by, bz = b
    return (
        aw * bw - ax * bx - ay * by - az * bz,
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
    )


def quat_rotate(q: tuple, v: tuple) -> tuple:
    w, x, y, z = q
    vx, vy, vz = v
    # v + 2w (q x v) + 2 q x (q x v)
    cx = y * vz - z * vy
    cy = z * vx - x * vz
    cz = x * vy - y * vx
    ccx = y * cz - z * cy
    ccy = z * cx - x * cz
    ccz = x * cy - y * cx
    return (vx + 2 * (w * cx + ccx), vy + 2 * (w * cy + ccy), vz + 2 * (w * cz + ccz))


def quat_angle_deg(a: tuple, b: tuple) -> float:
    """The angle in degrees between two rotations given as (w, x, y, z)."""
    na = math.sqrt(sum(c * c for c in a)) or 1.0
    nb = math.sqrt(sum(c * c for c in b)) or 1.0
    dot = abs(sum(x * y for x, y in zip(a, b)) / (na * nb))
    return math.degrees(2 * math.acos(min(1.0, dot)))


def _decompress_quaternion(packed: int) -> tuple:
    """KOTOR's 32-bit packed orientation, as (x, y, z, w)."""
    x = ((packed & 0x7FF) / 1023.0) - 1.0
    y = (((packed >> 11) & 0x7FF) / 1023.0) - 1.0
    z = ((packed >> 22) / 511.0) - 1.0
    rest = 1.0 - (x * x + y * y + z * z)
    w = math.sqrt(rest) if rest > 0 else 0.0
    return (x, y, z, w)


def _controllers(mdl: _Reader, keys: tuple, data: tuple) -> dict:
    key_offset, key_count, _ = keys
    data_offset, _data_count, _ = data
    out: dict[int, list] = {}
    for index in range(key_count):
        at = key_offset + index * 16
        ctype = mdl.u32(at)
        rows = mdl.u16(at + 6)
        time_start = mdl.u16(at + 8)
        value_start = mdl.u16(at + 10)
        columns = mdl.u8(at + 12)
        times = mdl.floats(data_offset + 4 * time_start, rows)
        if ctype == CTRL_ORIENTATION and columns == 2:
            packed = mdl.u32s(data_offset + 4 * value_start, rows)
            out[ctype] = [[times[r], *_decompress_quaternion(packed[r])] for r in range(rows)]
            continue
        width = columns & 0x0F
        if columns & CTRL_BEZIER:
            width *= 3
        values = mdl.floats(data_offset + 4 * value_start, width * rows)
        out[ctype] = [[times[r], *values[r * width : (r + 1) * width]] for r in range(rows)]
    return out


class _Loader:
    def __init__(self, path: Path, mdx_path: Path | None = None):
        self.path = Path(path)
        self.raw = self.path.read_bytes()
        if mdx_path is None:
            mdx_path = self.path.with_suffix(".mdx")
        self.mdx = Path(mdx_path).read_bytes() if Path(mdx_path).exists() else b""
        self.mdl = _Reader(self.raw, MDL_BASE)
        self.x = _Reader(self.mdx, 0)

    def load(self) -> Model:
        raw = _Reader(self.raw, 0)
        if raw.u32(0) != 0:
            raise ValueError(f"{self.path}: not a binary MDL file")
        mdl_size, mdx_size = raw.u32(4), raw.u32(8)
        m = self.mdl
        fp1, fp2 = m.u32(0), m.u32(4)
        self.game = "k2" if fp1 == MODEL_FP1_K2_PC else "k1"
        name = m.text(8, 32)
        root_offset = m.u32(40)
        model_type = m.u8(76)
        if model_type != 2:
            raise ValueError(f"{self.path}: model type {model_type}, expected 2")
        h = 80
        classification = CLASSIFICATIONS.get(m.u8(h), f"0x{m.u8(h):02x}")
        subclass = m.u8(h + 1)
        fog = m.u8(h + 3)
        child_models = m.u32(h + 4)
        anim_array = m.array(h + 8)
        bbox = m.floats(h + 24, 6)
        radius = m.f32(h + 48)
        anim_scale = m.f32(h + 52)
        supermodel = m.text(h + 56, 32)
        anim_root_offset = m.u32(h + 88)
        names_array = m.array(h + 104)
        name_offsets = m.u32s(names_array[0], names_array[1])
        self.names = [m.cstring(offset) for offset in name_offsets]
        self.nodes: list[Node] = []
        self.offset_names: dict[int, str] = {}
        self._node(root_offset, None, self.nodes, geometry=True)
        self.by_number = {node.number: node for node in self.nodes}
        # Skins name their bones by node number, so they resolve once every node is read.
        for node in self.nodes:
            if node.skin:
                self._resolve_bones(node)
        anim_root = self.offset_names.get(anim_root_offset)
        animations = []
        if anim_array[1]:
            for offset in m.u32s(anim_array[0], anim_array[1]):
                animations.append(self._animation(offset))
        return Model(
            path=self.path,
            name=name,
            game=self.game,
            fn_pointers=(fp1, fp2),
            classification=classification,
            subclassification=subclass,
            affected_by_fog=fog,
            child_models=child_models,
            supermodel=supermodel,
            animation_scale=anim_scale,
            bbox_min=tuple(bbox[:3]),
            bbox_max=tuple(bbox[3:]),
            radius=radius,
            anim_root=anim_root,
            names=self.names,
            nodes=self.nodes,
            animations=animations,
            mdl_size=mdl_size,
            mdx_size=mdx_size,
        )

    def _resolve_bones(self, node: Node) -> None:
        # The bone map has one entry per node of the model, in file order (depth
        # first, each node before its children). Each entry is the node's bone
        # slot in this skin, or a negative value or 0xffff when the node is not
        # one of its bones. kjk, xoreos and reone all read it this way
        # (crates/asset_odyssey/src/model.rs). The qbones and tbones arrays use
        # the same file order.
        bones: dict[int, str] = {}
        for place, slot in enumerate(node.skin.bonemap):
            if slot < 0 or slot >= 65535 or place >= len(self.nodes):
                continue
            bones[slot] = self.nodes[place].name
        count = max(bones) + 1 if bones else 0
        node.skin.bones = [bones.get(i, f"#{i}") for i in range(count)]

    def _node(self, offset: int, parent: str | None, out: list[Node], geometry: bool) -> Node:
        m = self.mdl
        flags = m.u16(offset)
        number = m.u16(offset + 2)
        name_index = m.u16(offset + 4)
        name = self.names[name_index] if name_index < len(self.names) else f"#{name_index}"
        node = Node(
            name=name,
            flags=flags,
            number=number,
            name_index=name_index,
            parent=parent,
            position=m.floats(offset + 16, 3),
            orientation=m.floats(offset + 28, 4),
        )
        self.offset_names[offset] = name
        children = m.array(offset + 44)
        keys = m.array(offset + 56)
        data = m.array(offset + 68)
        node.controllers = _controllers(m, keys, data) if keys[1] else {}
        out.append(node)
        at = offset + 80
        if geometry:
            at = self._payload(node, at)
        for child_offset in m.u32s(children[0], children[1]):
            child = self._node(child_offset, name, out, geometry)
            node.children.append(child.name)
        return node

    def _payload(self, node: Node, at: int) -> int:
        m = self.mdl
        flags = node.flags
        if flags & NODE_LIGHT:
            node.extra["light"] = {
                "flare_radius": m.f32(at),
                "priority": m.i32(at + 64),
                "ambient_only": m.u32(at + 68),
                "dynamic_type": m.u32(at + 72),
                "affect_dynamic": m.u32(at + 76),
                "shadow": m.u32(at + 80),
                "flare": m.u32(at + 84),
                "fading": m.u32(at + 88),
            }
            at += 92
        if flags & NODE_EMITTER:
            node.extra["emitter"] = {
                "update": m.text(at + 32, 32),
                "render": m.text(at + 64, 32),
                "blend": m.text(at + 96, 32),
                "texture": m.text(at + 128, 32),
            }
            at += 224
        if flags & NODE_REFERENCE:
            node.extra["reference"] = {"model": m.text(at, 32), "reattachable": m.u32(at + 32)}
            at += 36
        if flags & NODE_MESH:
            node.mesh, at = self._mesh(at)
        if flags & NODE_SKIN:
            node.skin = Skin()
            skin_at = at
            off_weights = m.i32(skin_at + 12)
            off_indices = m.i32(skin_at + 16)
            bonemap_offset = m.u32(skin_at + 20)
            bonemap_count = m.u32(skin_at + 24)
            qbones = m.array(skin_at + 28)
            tbones = m.array(skin_at + 40)
            node.skin.bone_nodes = [m.u16(skin_at + 64 + 2 * i) for i in range(16)]
            node.skin.bonemap = [int(v) for v in m.floats(bonemap_offset, bonemap_count)] if bonemap_count else []
            node.skin.qbones = [m.floats(qbones[0] + 16 * i, 4) for i in range(qbones[1])]
            node.skin.tbones = [m.floats(tbones[0] + 12 * i, 3) for i in range(tbones[1])]
            node.extra["skin_mdx"] = (off_weights, off_indices)
            at += 100
        if flags & NODE_DANGLY:
            node.dangly = Dangly()
            constraints = m.array(at)
            node.dangly.displacement = m.f32(at + 12)
            node.dangly.tightness = m.f32(at + 16)
            node.dangly.period = m.f32(at + 20)
            verts_offset = m.u32(at + 24)
            node.dangly.constraints = list(m.floats(constraints[0], constraints[1])) if constraints[1] else []
            if node.mesh and verts_offset:
                count = node.mesh.num_verts
                flat = m.floats(verts_offset, 3 * count)
                node.dangly.verts = [tuple(flat[3 * i : 3 * i + 3]) for i in range(count)]
            at += 28
        if flags & NODE_AABB:
            root = m.u32(at)
            node.aabb_nodes = self._count_aabb(root) if root else 0
            at += 4
        if flags & NODE_SABER:
            node.extra["saber"] = {"offsets": m.u32s(at, 5)}
            at += 20
        if node.mesh and self.mdx and not flags & NODE_SABER:
            self._vertices(node)
        return at

    def _count_aabb(self, offset: int) -> int:
        m = self.mdl
        count = 1
        left, right = m.u32(offset + 24), m.u32(offset + 28)
        if left:
            count += self._count_aabb(left)
        if right:
            count += self._count_aabb(right)
        return count

    def _mesh(self, at: int) -> tuple[Mesh, int]:
        m = self.mdl
        mesh = Mesh()
        faces = m.array(at + 8)
        bbox = m.floats(at + 20, 6)
        mesh.bbox_min, mesh.bbox_max = tuple(bbox[:3]), tuple(bbox[3:])
        mesh.radius = m.f32(at + 44)
        mesh.average = m.floats(at + 48, 3)
        mesh.diffuse = m.floats(at + 60, 3)
        mesh.ambient = m.floats(at + 72, 3)
        mesh.transparency_hint = m.u32(at + 84)
        mesh.texture1 = m.text(at + 88, 32)
        mesh.texture2 = m.text(at + 120, 32)
        mesh.texture3 = m.text(at + 152, 12)
        mesh.texture4 = m.text(at + 164, 12)
        index_counts = m.array(at + 176)
        mesh.animate_uv = m.u32(at + 232)
        mesh.uv_direction = m.floats(at + 236, 2)
        mesh.uv_jitter = m.f32(at + 244)
        mesh.uv_jitter_speed = m.f32(at + 248)
        mesh.mdx_stride = m.u32(at + 252)
        mesh.mdx_bitmap = m.u32(at + 256)
        names = ["vertex", "normal", "color", "uv1", "uv2", "uv3", "uv4", "tangent1", "tangent2", "tangent3", "tangent4"]
        mesh.mdx_offsets = {key: m.i32(at + 260 + 4 * i) for i, key in enumerate(names)}
        mesh.num_verts = m.u16(at + 304)
        mesh.num_textures = m.u16(at + 306)
        mesh.lightmapped = m.u8(at + 308)
        mesh.rotate_texture = m.u8(at + 309)
        mesh.background = m.u8(at + 310)
        mesh.shadow = m.u8(at + 311)
        mesh.beaming = m.u8(at + 312)
        mesh.render = m.u8(at + 313)
        tail = at + 314
        if self.game == "k2":
            mesh.dirt = (m.u8(tail), m.u16(tail + 2), m.u16(tail + 4), m.u8(tail + 6))
            tail += 8
        mesh.total_area = m.f32(tail + 2)
        mesh.mdx_data_offset = m.u32(tail + 10)
        vert_array = m.u32(tail + 14)
        end = tail + 18
        for i in range(faces[1]):
            f = faces[0] + 32 * i
            mesh.faces.append(
                Face(
                    normal=m.floats(f, 3),
                    distance=m.f32(f + 12),
                    material=m.u32(f + 16),
                    adjacent=(m.u16(f + 20), m.u16(f + 22), m.u16(f + 24)),
                    verts=(m.u16(f + 26), m.u16(f + 28), m.u16(f + 30)),
                )
            )
        if index_counts[1]:
            mesh.index_count = m.u32(index_counts[0])
        if vert_array and mesh.num_verts:
            flat = m.floats(vert_array, 3 * mesh.num_verts)
            mesh.mdl_positions = [tuple(flat[3 * i : 3 * i + 3]) for i in range(mesh.num_verts)]
        return mesh, end

    def _vertices(self, node: Node) -> None:
        mesh = node.mesh
        x = self.x
        stride = mesh.mdx_stride
        base = mesh.mdx_data_offset
        bits = mesh.mdx_bitmap
        offsets = mesh.mdx_offsets

        def column(key: str, width: int) -> list:
            off = offsets[key]
            return [x.floats(base + v * stride + off, width) for v in range(mesh.num_verts)]

        if bits & MDX_VERTEX:
            mesh.positions = column("vertex", 3)
        if bits & MDX_NORMAL:
            mesh.normals = column("normal", 3)
        if bits & MDX_COLOR:
            mesh.colors = column("color", 3)
        for n, flag in ((1, MDX_UV1), (2, MDX_UV2), (3, MDX_UV3), (4, MDX_UV4)):
            if bits & flag:
                mesh.uv[n] = column(f"uv{n}", 2)
        for n, flag in ((1, MDX_TANGENT1), (2, MDX_TANGENT2), (3, MDX_TANGENT3), (4, MDX_TANGENT4)):
            if bits & flag:
                mesh.tangents[n] = column(f"tangent{n}", 9)
        if node.skin:
            off_weights, off_indices = node.extra["skin_mdx"]
            node.skin.weights = [x.floats(base + v * stride + off_weights, 4) for v in range(mesh.num_verts)]
            node.skin.indices = [
                tuple(int(f) for f in x.floats(base + v * stride + off_indices, 4)) for v in range(mesh.num_verts)
            ]

    def _animation(self, offset: int) -> Animation:
        m = self.mdl
        name = m.text(offset + 8, 32)
        root_offset = m.u32(offset + 40)
        length = m.f32(offset + 80)
        transition = m.f32(offset + 84)
        root = m.text(offset + 88, 32)
        events_array = m.array(offset + 120)
        events = []
        for i in range(events_array[1]):
            e = events_array[0] + 36 * i
            events.append((m.f32(e), m.text(e + 4, 32)))
        nodes: list[Node] = []
        self._node(root_offset, None, nodes, geometry=False)
        return Animation(name, length, transition, root, events, nodes)


def load(path: Path | str, mdx_path: Path | str | None = None) -> Model:
    """Read an MDL file and its MDX file (by default the MDX beside it)."""
    return _Loader(Path(path), Path(mdx_path) if mdx_path else None).load()
