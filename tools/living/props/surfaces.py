"""What the props are made of: painted metal, bare steel, rust, rubber, cloth
and so on, as Blender materials that are baked into the sheets.

Every point of a prop carries the numbers that its surface reads:

- `place`: where it is in the model, so that dirt and rust run on from one
  part to the next.
- `tint`: its colour.
- `look`: how worn and how dirty it is, and how rough, from 0 to 1.
- `more`: a number of its own for each part, 1 where the model stands on the
  ground, and how brightly it glows.
- `picture`: its place on the sheet of pictures (`pictures.py`), and `cell`,
  where its own picture lies there (left, bottom, right, top)."""
import bpy
import numpy as np

STEEL, RUST, RUST_DARK, GRIME = (0.23, 0.225, 0.215), (0.20, 0.072, 0.024), (0.055, 0.024, 0.013), (0.022, 0.018, 0.013)


class Val:
    """A number or a colour that a material works out."""

    tree = None

    def __init__(self, socket):
        self.socket = socket

    def __add__(self, other):
        return math("ADD", self, other)

    def __sub__(self, other):
        return math("SUBTRACT", self, other)

    def __rsub__(self, other):
        return math("SUBTRACT", other, self)

    def __mul__(self, other):
        return math("MULTIPLY", self, other)

    def __truediv__(self, other):
        return math("DIVIDE", self, other)

    __radd__, __rmul__ = __add__, __mul__


def node(kind, inputs=(), out=0, **settings):
    made = Val.tree.nodes.new(kind)
    for name, value in settings.items():
        setattr(made, name, value)
    for name, value in dict(inputs).items():
        socket = made.inputs[name]
        if isinstance(value, Val):
            Val.tree.links.new(value.socket, socket)
        elif isinstance(value, tuple) and len(value) == 3 and socket.type == "RGBA":
            socket.default_value = (*value, 1)
        else:
            socket.default_value = value
    return Val(made.outputs[out])


def math(operation, a, b=0.0):
    return node("ShaderNodeMath", {0: a, 1: b}, operation=operation)


def low(a, b):
    return math("MINIMUM", a, b)


def high(a, b):
    return math("MAXIMUM", a, b)


def clear(value):
    return node("ShaderNodeClamp", {0: value})


def step(value, start, end, to=(0.0, 1.0)):
    """Goes softly from `to[0]` to `to[1]` as the value goes from start to end."""
    return node("ShaderNodeMapRange", {0: value, 1: start, 2: end, 3: to[0], 4: to[1]}, interpolation_type="SMOOTHSTEP")


def blend(a, b, share):
    """Colours."""
    return node("ShaderNodeMix", {0: share, 6: a, 7: b}, out=2, data_type="RGBA")


def between(a, b, share):
    """Numbers."""
    return a + (b - a) * share if isinstance(a, Val) else (b - a) * share + a


def bright(colour, by):
    return node("ShaderNodeVectorMath", {0: colour, 3: by}, operation="SCALE")


def parts(vector):
    made = Val.tree.nodes.new("ShaderNodeSeparateXYZ")
    Val.tree.links.new(vector.socket, made.inputs[0])
    return [Val(out) for out in made.outputs]


def three(x, y, z):
    return node("ShaderNodeCombineXYZ", {0: x, 1: y, 2: z})


def attribute(name):
    return node("ShaderNodeAttribute", attribute_name=name, out="Vector")


class Point:
    """What every surface starts from."""

    def __init__(self):
        self.place = attribute("place")
        self.x, self.y, self.z = parts(self.place)
        self.tint = node("ShaderNodeAttribute", attribute_name="tint", out="Color")
        self.wear, self.dirt, self.rough = parts(attribute("look"))
        self.own, self.ground, self.glow = parts(attribute("more"))
        self.nx, self.ny, self.nz = parts(node("ShaderNodeNewGeometry", out="True Normal"))
        picture = node("ShaderNodeTexImage", {0: attribute("picture")}, image=bpy.data.images["pictures"], extension="CLIP", interpolation="Linear")
        cell = node("ShaderNodeAttribute", attribute_name="cell", out="Color")
        left, bottom, right = parts(cell)
        top = Val(cell.socket.node.outputs["Alpha"])
        u, v, _ = parts(attribute("picture"))
        inside = low(low(math("GREATER_THAN", u, left), math("LESS_THAN", u, right)), low(math("GREATER_THAN", v, bottom), math("LESS_THAN", v, top)))
        self.seen, self.cover = picture, Val(picture.socket.node.outputs[1]) * inside
        self.flat = node("ShaderNodeNewGeometry", out="Normal")
        self.shift = node("ShaderNodeVectorMath", {0: self.place, 1: three(self.own * 7.0, self.own * 13.0, self.own * 3.0)})

    def noise(self, scale, detail=4.0, rough=0.55, stretch=(1, 1, 1), own=False):
        at = self.shift if own else self.place
        if stretch != (1, 1, 1):
            at = node("ShaderNodeVectorMath", {0: at, 1: stretch}, operation="MULTIPLY")
        return node("ShaderNodeTexNoise", {"Vector": at, "Scale": scale, "Detail": detail, "Roughness": rough})

    def cells(self, scale, feature="F1", own=False, stretch=(1, 1, 1)):
        at = node("ShaderNodeVectorMath", {0: self.shift if own else self.place, 1: stretch}, operation="MULTIPLY")
        return node("ShaderNodeTexVoronoi", {"Vector": at, "Scale": scale}, feature=feature)

    def shade(self, reach, inside=False):
        """How open the place is, from 0 (closed) to 1, `reach` metres out."""
        return node("ShaderNodeAmbientOcclusion", {"Distance": reach}, out="AO", samples=8, inside=inside)

    def edge(self, width=0.032):
        """1 on edges that stick out: where the way the surface looks changes
        within `width` metres, and nothing stands before it."""
        true = node("ShaderNodeNewGeometry", out="True Normal")
        turned = lambda a: 1.0 - node("ShaderNodeVectorMath", {0: a, 1: true}, operation="DOT_PRODUCT", out="Value")  # noqa: E731
        soft = node("ShaderNodeBevel", {0: width}, samples=6)
        return step(turned(soft) + turned(self.flat) * 0.8, 0.004, 0.20) * step(self.shade(0.02), 0.66, 0.92)


class Made:
    """What a surface gives to the sheets."""

    def __init__(self, colour, rough, metal=0.0, relief=0.0, glow=None, soft=0.003):
        self.colour, self.rough, self.metal, self.relief, self.glow, self.soft = colour, rough, metal, relief, glow, soft


def dirtied(p, colour, rough, metal, open_far, more=1.0):
    """Grime in the corners, at the foot and in runs down the walls."""
    walls = step(math("ABSOLUTE", p.nz), 0.75, 0.35)
    runs = step(p.noise(1.0, 3.0, 0.5, (26, 26, 1.1)), 0.5, 0.72) * walls * step(p.noise(1.7), 0.35, 0.62)
    foot = step(p.z + p.noise(6.0) * 0.22, 0.46, 0.08) * p.ground
    corner = step(open_far + (p.noise(14.0) - 0.5) * 0.35, 0.72, 0.3)
    patch = step(p.noise(3.1, 6.0, 0.62), 0.46, 0.70) * 0.62
    film = step(p.noise(1.3, 8.0, 0.7), 0.30, 0.70) * 0.35
    amount = clear((corner * 0.9 + foot * 0.9 + runs * 0.8 + patch + film) * p.dirt * more)
    colour = blend(colour, GRIME, amount * 0.86)
    # Water has run clean, smooth ways through the dirt.
    wet = step(p.noise(1.0, 2.0, 0.5, (17, 17, 0.7)), 0.56, 0.7) * walls
    rough = between(between(rough, 0.82, amount * 0.8), 0.3, wet * 0.45)
    return colour, rough, between(metal, 0.0, amount * 0.8)


def paint(p):
    """Enamel over steel. It has chipped at the edges, and rust creeps out from
    the chips."""
    edge, open_far = p.edge(), p.shade(0.22)
    uneven = p.noise(11.0, 7.0, 0.68)
    fine = p.noise(70.0, 3.0, 0.6)
    worn = edge * 0.62 + (uneven - 0.5) * 1.35 + (fine - 0.5) * 0.35 + p.wear * 0.40
    scratch = step(p.noise(1.0, 2.0, 0.4, (9, 70, 60), own=True), 0.70, 0.735) * step(p.noise(4.0, own=True), 0.52, 0.62)
    chip = high(step(worn, 0.56, 0.60), scratch * p.wear * 0.9)
    halo = step(worn, 0.40, 0.57) * step(p.noise(5.0), 0.40, 0.60)
    faded = blend(p.tint, bright(p.tint, 0.62), step(p.noise(2.3, 5.0), 0.38, 0.66))
    faded = blend(faded, (0.30, 0.29, 0.26), step(p.noise(4.2, 6.0, 0.6), 0.50, 0.78) * 0.24)
    faded = blend(faded, p.seen, p.cover * step(p.noise(24.0, 5.0, 0.7), 0.24, 0.40))
    faded = bright(faded, between(0.90, 1.12, p.own))
    walls = step(math("ABSOLUTE", p.nz), 0.75, 0.35)
    bleed = step(p.noise(1.0, 4.0, 0.6, (34, 34, 2.2)), 0.56, 0.74) * step(p.noise(3.3), 0.46, 0.62) * walls * p.wear
    halo = clear(halo + bleed * 0.8)
    rusted = blend(RUST, RUST_DARK, p.noise(38.0, 5.0, 0.7))
    bare = blend(bright((*STEEL,), between(0.65, 1.25, fine)), rusted, step(p.noise(13.0, 5.0), 0.40, 0.60) * 0.9)
    colour = blend(blend(faded, rusted, halo * 0.62), bare, chip)
    rough = between(between(p.rough + (uneven - 0.5) * 0.22, 0.78, halo * 0.6), 0.45, chip)
    colour, rough, metal = dirtied(p, colour, rough, chip * 0.55, open_far)
    relief = chip * -0.0011 + halo * uneven * 0.0012 + p.noise(3.4, 2.0) * 0.0045 * p.wear
    return Made(colour, rough, metal, relief)


def steel(p):
    """Bare, stained, scratched steel."""
    edge, open_far = p.edge(), p.shade(0.2)
    streak = p.noise(1.0, 4.0, 0.7, (5, 60, 60), own=True)
    cloud = p.noise(5.0, 6.0, 0.62)
    colour = bright(blend(p.tint, bright(p.tint, 0.45), step(cloud, 0.36, 0.68)), between(0.72, 1.28, streak))
    rust_share = step(p.noise(8.0, 8.0, 0.7) + p.wear * 0.24 + (1.0 - open_far) * 0.12, 0.60, 0.76)
    rusted = blend(RUST, RUST_DARK, p.noise(30.0, 5.0, 0.7))
    colour = blend(colour, rusted, rust_share * 0.92)
    colour = blend(colour, p.seen, p.cover * 0.85)
    colour = blend(colour, (0.40, 0.39, 0.37), edge * 0.6 * (1.0 - rust_share * 0.6))
    rough = between(p.rough + (streak - 0.5) * 0.3, 0.86, rust_share)
    colour, rough, metal = dirtied(p, colour, rough, 0.72 * (1.0 - rust_share), open_far, 0.8)
    return Made(colour, rough, metal, rust_share * p.noise(55.0) * 0.0014 + streak * 0.0003 + p.noise(4.0, 2.0) * 0.003 * p.wear)


def rust(p):
    """Metal that the rain has had for years. The tint is what is left of its
    paint, and `wear` is how much of that is gone."""
    open_far = p.shade(0.2)
    flakes, cloud = p.noise(16.0, 8.0, 0.72), p.noise(2.6, 5.0)
    colour = blend(blend((0.215, 0.080, 0.026), (0.085, 0.033, 0.015), step(flakes, 0.34, 0.60)), RUST_DARK, step(cloud + (flakes - 0.5) * 0.5, 0.42, 0.70))
    left = step(p.noise(4.6, 8.0, 0.7) - p.wear * 0.34 - p.edge() * 0.25, 0.30, 0.345)
    colour = blend(colour, bright(p.tint, between(0.6, 1.1, cloud)), left)
    colour = blend(colour, p.seen, p.cover * left)
    colour, rough, metal = dirtied(p, colour, between(between(0.88, 0.70, flakes), p.rough, left), 0.12, open_far)
    return Made(colour, rough, metal, left * 0.0013 + flakes * 0.0022)


def rubber(p):
    dust = step(p.noise(9.0, 6.0, 0.65), 0.46, 0.72)
    colour = blend(bright(p.tint, between(0.7, 1.2, p.noise(16.0))), (0.085, 0.075, 0.062), dust * 0.55 * p.dirt)
    colour, rough, metal = dirtied(p, colour, p.rough, 0.0, p.shade(0.12), 0.7)
    return Made(blend(colour, bright(p.tint, 2.2), p.edge(0.012) * 0.3), rough, metal, p.noise(50.0) * 0.0004)


def plastic(p):
    """Moulded plastic, enamel, glass and glazed clay."""
    edge = p.edge(0.012)
    scuff = step(p.noise(34.0, 6.0, 0.72), 0.54, 0.66) * p.wear
    colour = blend(bright(p.tint, between(0.82, 1.14, p.noise(4.0))), p.seen, p.cover)
    colour = blend(colour, blend(colour, (0.42, 0.40, 0.36), 0.5), clear(edge * 0.7 + scuff * 0.5))
    colour, rough, metal = dirtied(p, colour, between(p.rough, 0.7, scuff), 0.0, p.shade(0.1), 0.75)
    return Made(colour, rough, metal, p.noise(20.0) * 0.0006)


def cloth(p):
    """Woven stuff: faded, stained, and wet at its lower edge. Its threads are
    too thin for the sheet, so `weave.py` draws them."""
    crease = p.noise(5.5, 5.0, 0.6)
    dyed = blend(p.tint, p.seen, p.cover)
    colour = bright(dyed, between(0.68, 1.22, crease) + (p.noise(90.0, 2.0) - 0.5) * 0.5)
    colour = blend(colour, blend(dyed, (0.36, 0.33, 0.28), 0.5), step(p.noise(2.0, 6.0, 0.65), 0.50, 0.75) * 0.5)
    stain = step(p.noise(3.4, 7.0, 0.68, own=True), 0.55, 0.64) * 0.75 + step(p.noise(1.0, 3.0, 0.5, (15, 15, 1.4)), 0.56, 0.72) * 0.55
    ring_ = step(math("ABSOLUTE", p.noise(2.3, 5.0, own=True) - 0.5), 0.022, 0.004) * 0.5
    colour = blend(colour, blend(dyed, GRIME, 0.8), clear((stain + ring_) * p.dirt))
    colour = blend(colour, GRIME, step(p.shade(0.18), 0.6, 0.2) * 0.45)
    # Low creases: the rain's film of water makes foil of sharp ones.
    return Made(colour, between(p.rough, 0.98, crease), 0.0, crease * 0.003 + p.noise(38.0, 4.0) * 0.0004, soft=0.002)


def board(p):
    """Pressed board, sacking and food: rough things without a shine."""
    grain = p.noise(1.0, 5.0, 0.65, (70, 70, 9))
    colour = blend(bright(p.tint, between(0.62, 1.25, grain)), p.seen, p.cover)
    colour, rough, metal = dirtied(p, colour, 0.86, 0.0, p.shade(0.12), 0.8)
    return Made(colour, rough, metal, grain * 0.0012 + p.noise(25.0) * 0.001)


def embers(p):
    """Coal that glows in its cracks."""
    crack = p.cells(17.0, "DISTANCE_TO_EDGE")
    lump = p.noise(30.0, 5.0)
    heat = clear(step(crack + (lump - 0.5) * 0.12, 0.13, 0.0) + step(p.noise(5.0, 3.0), 0.46, 0.66) * 0.5)
    ash = step(p.noise(12.0, 5.0), 0.50, 0.68)
    colour = blend(blend((0.02, 0.017, 0.015), (0.27, 0.25, 0.23), ash * 0.6), (0.4, 0.08, 0.015), heat)
    glow = blend(bright(blend((0.65, 0.05, 0.003), (1.0, 0.36, 0.05), step(heat, 0.45, 1.0)), step(heat, 0.08, 0.7)), (0, 0, 0), 0.0)
    return Made(colour, 0.95, 0.0, lump * 0.004 - heat * 0.004, bright(glow, p.glow))


def glow(p):
    """Lamps, tubes and hot wire. The tint is the light."""
    white = blend(p.tint, (1.0, 0.98, 0.92), 0.25)
    return Made(blend(white, (0.5, 0.48, 0.44), 0.35), 0.35, 0.0, 0.0, bright(p.tint, p.glow * between(0.82, 1.08, p.noise(7.0))))


def screen(p):
    """A lit picture behind smeared glass."""
    smear = step(p.noise(6.0, 6.0, 0.65), 0.45, 0.72)
    dust = step(p.shade(0.06), 0.85, 0.4)
    lit = bright(p.seen, p.glow * between(1.0, 0.72, smear))
    return Made(blend((0.012, 0.015, 0.017), GRIME, dust), between(0.14, 0.5, smear), 0.0, 0.0, blend(lit, (0, 0, 0), dust * 0.8), soft=0.001)


SURFACES = {f.__name__: f for f in (paint, steel, rust, rubber, plastic, cloth, board, embers, glow, screen)}


def make(name, picture_sheet):
    """The Blender material of a surface, with one output for each picture
    that is baked from it (`show`)."""
    if "pictures" not in bpy.data.images:
        side = picture_sheet.shape[0]
        image = bpy.data.images.new("pictures", side, side, alpha=True, float_buffer=True, is_data=True)
        linear = picture_sheet.astype(np.float32).copy()
        linear[..., :3] = np.maximum(linear[..., :3], 0) ** 2.2
        image.pixels.foreach_set(linear.ravel())
        image.alpha_mode = "CHANNEL_PACKED"
    material = bpy.data.materials.new(name)
    material.use_nodes = True
    tree = material.node_tree
    tree.nodes.clear()
    Val.tree = tree
    made = SURFACES[name](p := Point())
    soft = node("ShaderNodeBevel", {0: made.soft}, samples=8)
    bump = node("ShaderNodeBump", {"Height": made.relief, "Normal": soft, "Distance": 1.0, "Strength": 1.0})
    shiny = node("ShaderNodeBsdfDiffuse", {"Normal": bump})
    numbers = node("ShaderNodeCombineColor", {0: clear(made.rough), 1: made.metal, 2: step(p.shade(0.10), 0.1, 0.95, (0.12, 1.0))})
    out = tree.nodes.new("ShaderNodeOutputMaterial")
    plain = {}
    for key, colour in (("colour", made.colour), ("numbers", numbers), ("glow", made.glow or (0.0, 0.0, 0.0))):
        plain[key] = node("ShaderNodeEmission", {0: colour}).socket
    plain["normal"] = shiny.socket
    material["ways"] = {key: [socket.node.name] for key, socket in plain.items()}
    material["out"] = out.name
    target = tree.nodes.new("ShaderNodeTexImage")
    target.name = "target"
    tree.nodes.active = target
    return material


def show(material, key):
    tree = material.node_tree
    source = tree.nodes[material["ways"][key][0]]
    tree.links.new(source.outputs[0], tree.nodes[material["out"]].inputs[0])
