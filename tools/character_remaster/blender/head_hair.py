"""Step H4: build Bastila's hair from the head sculpt as a shell, gold ties and hair cards.

The input is the head of step H3 after `head_bake.py`, the head sculpt's
detail file of step H2, and the sheet of hair strands from
`hair_strands.py`. The script replaces the head's dangly mesh HAIR with the
new hair, and it turns the second dangly mesh, hairbangs, into an empty
node, because the new HAIR holds all of her hair. The script does these
things.

1. It hangs the head on the body's headhook, so that it stands where the
   sculpt was fitted, as `head_bake.py` does.
2. It deletes the diagonal lock across her forehead from the sculpt's hair,
   because the owner asked for it to go. In the sculpt the lock is 53 small
   strand pieces in a band that runs from 34 mm above her right eye to
   about 70 mm above her left eye. A loose piece is deleted when the middle
   of its box lies within 7 mm of the band's middle line and between 40 mm
   to her left and 64 mm to her right of the head's middle, and when its
   whole box lies from 25 mm to 76 mm above the eyes. The roots of her left
   fringe lie further out at the temple and stay.
   It then reads the direction of the hair's strands from the sculpt. The
   sculpt's hair texture shows the strands as stripes. At 30,000 points
   spread over the hair by area, the script finds the direction of the
   stripes in the texture (with a structure tensor), and carries it from
   the texture onto the surface through each triangle's texture
   coordinates. Each direction is then averaged with the directions within
   5 mm, twice, so that single stray points do not bend the flow.
3. It builds the shell. The shell is a smooth copy of the outside of the
   sculpt's hair. The hair is thickened by 4 mm and remeshed on a 4 mm
   grid. The result is smoothed 4 times at half strength and then put back
   onto the sculpt's hair, 0.4 mm outside it. The remesh is a closed skin
   with an inner side as well as an outer side, and the sculpt's hair is
   made of thin sheets, so both sides land on the front of the same sheet,
   facing opposite ways. A face whose normal points against the sculpt
   surface nearest to it is deleted, and so is a face whose normal ray
   meets the shell from behind within 30 cm. On Bastila that deletes 10,328
   of 24,140 faces. Loose crumbs smaller than 1 cm² are dropped, and the
   rest is reduced to about 4,000 triangles. A finer grid left the shell in
   shards, and a 6 mm grid broke it into pieces with holes. Holes in the
   shell whose edge is shorter than 30 mm are filled. The grid fuses locks
   that hang close together, and the shell then spans the gap between them
   with a web. Below 20 mm above the eyes, more than 45 mm to the side of
   the head's middle and in front of the ears, a face of the shell whose
   middle lies more than 2 mm from the sculpt's hair is deleted. A loose piece of the
   shell smaller than 3 cm² over the forehead or the temples is dropped.
   The shell's open edges are smoothed along their length 8 times, each
   time halfway toward their neighbours and then 53% of the way back, so
   that the edges of the broad locks run smoothly instead of breaking into
   hooks. Then the shell over her forehead and temples is laid down toward
   the skin. A point more than 2 mm off the skin keeps 2 mm plus 20% of the
   rest of its distance, so the two sides of a lock keep their order. The
   pull is full on points up to 12 mm off the skin and fades to nothing at
   20 mm, so that the roll keeps its volume. This covers the area from
   12 mm to 80 mm above the eyes and up to 85 mm to each side of the head's
   middle, on the forehead and on the temples in front of the ears, and the
   pull fades out over 8 mm at its edges. In the sculpt the roots of her
   left fringe stand 5 to 16 mm off the skin, and the game showed the
   background through that gap. Where the shell's open edge still lies
   more than 3 mm from the forehead or a temple, up to 110 mm above the
   eyes, a band of faces runs from the edge to the nearest skin, so that
   neither the dark inside of the roll nor the hollow head shows. Last,
   the centre line at the back of her head, between the two tails, is
   pressed in by up to 8 mm toward the head's middle, so that the division
   between the tails reads. The press is full on the middle line and fades
   out 18 mm to each side.
4. It builds the gold: the crown clasp and the two rings that tie the
   tails. The gold is already closed and thinner than the shell's grid, so
   it is only reduced, to about 1,200 triangles. Each ring is a band about
   as tall as it is wide, so its axis is taken from its surface normals:
   the axis is the direction that the normals avoid.
5. It grows the hair cards. Guide curves run over the shell along the
   strand direction, about 6 mm apart, as evenly spaced streamlines. A
   curve stops where it comes within 2.5 mm of another curve, where it
   turns by more than 30 degrees in one 2.5 mm step, where the shell ends,
   or at 120 mm. A curve also stops where it would jump across a gap to the
   next lock: where the middle of a step lies more than 1.2 mm off the
   shell, or where the shell's normal turns by more than 60 degrees in one
   step. A curve shorter than 18 mm is dropped. Each curve is resampled
   every 6 mm. A curve that turns by more than 60 degrees over two pieces
   is dropped, because such cards stood out as broad flaps at the roots of
   her left fringe. The rest are smoothed 4 times with their ends held and
   laid back onto the shell. A card that does not hang is dropped when 60%
   of its points lie over the forehead or the temples, up to 65 mm above
   the eyes, because the cards' ends showed there as square steps and
   tabs along the hairline. A card that does not hang is also dropped
   when it comes within 4 mm of the crown clasp, and a card that is at its
   narrowest at 40% of its points is dropped as a loose thread. Each curve
   becomes
   one card: a strip 7 to 10 mm wide that lies on the shell. A card on the
   head lifts from 0.4 mm at its root to 1.5 mm at its tip, and a card
   that hangs lifts to 2.5 mm. Where a card's edge would lie more than
   1.5 mm further from the shell than the card's lift, the card narrows
   there, by a quarter at a time and down to 2 mm wide, so that it does not
   stick out past the edge of a thin lock. A card's root also starts at 40%
   of its width and widens to its full width over 12 mm, so that no card
   ends in a square. The root of each curve is its higher and
   more forward end, because her hair is combed back and down. At the
   back of her head the hair parts down the middle and runs sideways to
   the two tails, so the cards there run across the head.
   The cards are built directly from the curves in Python. The plan named
   Geometry Nodes' Curve to Mesh for this, and the result is the same: a
   strip along each curve with its texture running from root to tip.
6. It closes the head skin's opening under the hair with a cap. The
   original head leaves the scalp open for its hair, and the sculpt's hair
   does not cover that opening behind the ears. The cap is a height field
   over the plane of the opening's edge: 6 rings of 48 points shrink from
   the edge toward the middle and rise in a gentle dome, kept 2 mm inside
   the shell. Its edge is the skin's own edge, which the head bone holds
   fully, so the cap, which the hair's node carries, never parts from it.
   The original head's skin has no ears either, because the original hair
   carried them. The script takes both ears from the sculpt's face part,
   welds each into one piece, and moves the cap's points near each ear
   inward, so that the cap does not cover the ear.
7. It lays out one texture sheet, `p_bastilah_hr`. The top half holds the
   shell, the cap and the gold, unwrapped and packed without turning. The
   cap's islands get 30% of the texels their size would give, because the
   hair hides most of the cap. The bottom half holds the eight strips of
   hair strands. Dense strips go on the cards that lie on the head, clumped
   strips on the cards that hang, and one card in five takes a sparse
   strip.
8. It bakes the shell, the cap and the gold from the sculpt with Cycles: the
   colour without light, the normal map in tangent space and the
   roughness, and then the ambient occlusion with the head skin in place.
   The sculpt's parts are baked with no metalness, because Cycles bakes
   the colour of a metal as black. The gold is metal in the game's map.
   Texels of the shell and the cap that no ray reached, or whose ray
   caught the sculpt's skin through a gap in its hair, take the colour of
   the nearest texel that caught hair. Unbaked gold takes the nearest
   baked gold. The hair's colours, on the shell and on the strand strips
   but not on the gold or the ears, are multiplied by 0.67 times the square
   root of their brightness over the hair's median brightness, in sRGB,
   and moved up to 15% of the way toward their own grey, so the base gets
   darker while the lit ridges keep their light. The cavity keeps 80% of its
   depth down to a floor of 0.4, so the roots read darker than the ridges.
9. It sets how each vertex sways. The tails below the two gold rings and
   the locks that hang in front of the ears sway. Everything on the head
   is held, and so is the cap. A held vertex gets a sway weight of 0. A
   swaying vertex gets 0.97 where it starts to hang and 0.86 at the tip,
   which are the values the original hair used. Each hanging card is
   joined to its tail or lock at one vertex, so that kjk's strand solver
   moves the tail and its cards as one strand. The tails are then kept
   inside their gold rings. Within a ring's height, every point of hair
   outside the ring's inner side, measured slice by slice along the axis,
   moves in toward the ring's axis until it lies 0.8 mm inside it. A point
   up to 4 mm inside it moves out onto it, so the bands sit on the hair. For 8 mm above and below the ring, the hair may
   flare out again by 1 mm for each mm along the axis.
10. It gives the hair back faces. kjk culls back faces, as KOTOR does, so a
    thin sheet seen from behind would vanish. Every face of the shell, the
    cap and the gold gets a copy with its corners in the other order, and
    so does every card face that sways. Each copy's vertices sit 0.05 mm
    behind the originals, which is within kjk's 0.1 mm weld, so each copy
    sways with its front.
11. It writes the texture sheet as PNG files, the head with its new hair as a
    .blend file, a report, and pictures from 5 directions. The pictures
    hide back faces, as kjk does.

Run through run_blender.py:
    python run_blender.py head_hair.py -- --head head-75-3-head-baked.blend --body p_bastilabb.mdl \\
        --detail head-75-3-detail.blend --sculpt head-75-3 --strands <hair_strands folder> \\
        --head-texture p_bastilah04.png --out <folder> --name head-75-3
"""

from __future__ import annotations

import argparse
import json
import math
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Matrix, Vector  # noqa: E402
from mathutils.bvhtree import BVHTree  # noqa: E402
from mathutils.kdtree import KDTree  # noqa: E402

import game_bake  # noqa: E402
import kb_common  # noqa: E402
import pose_guides  # noqa: E402
import uv_raster  # noqa: E402

HAIR = "HAIR"
BANGS = "hairbangs"
SKIN = "head"
TEXTURE = "p_bastilah_hr"
# The shell and the gold: how much the hair is thickened, the remesh grid and the triangles kept (m, count).
SHELL_THICKEN = 0.004
SHELL_VOXEL = 0.004
SHELL_TRIANGLES = 4000
# After the remesh, the shell is smoothed this many times at half strength, and then put back onto the sculpt's
# hair, this far outside it (m). A 6 mm grid broke the shell into pieces with holes.
SHELL_SMOOTH = 4
SHELL_OFFSET = 0.0004
GOLD_VOXEL = 0.0
# A loose piece of the remeshed shell smaller than this is a crumb of the sculpt and goes (m²).
SMALLEST_PIECE = 0.0001
# After the reduction, a hole in the shell whose edge is shorter than HOLE_EDGE is filled (m). Astra's review saw
# a pinhole at the rear point of her crown and small openings under the roll.
HOLE_EDGE = 0.03
# The remeshed shell is a closed skin around the thickened hair, so it has an inner side as well as an outer
# one, and the shrinkwrap lays both sides onto the front of the sculpt's thin hair sheets. A face belongs to
# the inner side if it faces against the sculpt surface nearest to it, or if a ray along its normal meets the
# shell from behind within INNER_REACH. A face that faces the skin is kept: the underside of the roll of hair
# over her forehead faces the skin, and it shows.
INNER_REACH = 0.3
RAY_START = 0.0005
# The head skin has an opening under the hair, as the original head has. The hair closes it with a cap that
# follows the skull: CAP_RINGS rings of points run from the opening's edge to its middle, and every ring but the
# edge has CAP_POINTS points. A cap point lies on the sculpt's face part where a ray from the head's middle meets
# it within CAP_TRUST of the plain curve between the edge and the middle, and at least CAP_UNDER inside the shell.
# The cap's islands get CAP_TEXELS of the texel share their size would give, because the hair hides most of it.
CAP_RINGS = 6
CAP_POINTS = 48
CAP_TRUST = 0.15
CAP_UNDER = 0.002
CAP_SMOOTH = 10
# Behind the top of her forehead the cap dipped into a trough under the roll, and from her left side the game
# showed the room through it, along a channel under the hair to her right side. The cap's inner points at the front
# are lifted straight up by up to CAP_LIFT, but never closer than CAP_UNDER below the shell. The lift is full on
# points no more than CAP_FRONT[0] behind the eyes and fades to nothing at CAP_FRONT[1] behind them (m).
CAP_LIFT = 0.03
CAP_FRONT = (0.005, 0.025)
# The cap's rings lie about 15 mm apart, and the lift turned its few faces at the front into flat panels under the
# roll. Astra's fifth review saw them from the front. Before the lift, each inner edge of the cap whose two ends are
# lifted is cut into CAP_FRONT_CUTS + 1 pieces, so that the cap follows the roll's underside more closely. The
# opening's edge is not cut.
CAP_FRONT_CUTS = 1
CAP_TEXELS = 0.3
# kjk culls back faces, as KOTOR does, unless a texture's TXI says `decal`, and `decal` would also make the
# hair a blended surface. So the hair carries its own back faces: a copy of a face with its corners in the
# other order, on copies of its vertices. Every face of the shell, the cap and the gold gets one, and so
# does every card face with a swaying vertex. A first try gave back faces only to the shell faces whose
# backs rays from 160 directions met, 3 mm apart, and kjk's pictures still showed small holes under the
# roll of hair over her forehead. Each copied vertex sits BACK_OFFSET behind its original, so that a ray
# tracer meets the front first from outside. kjk's strand solver joins vertices closer than 0.1 mm, so each
# copy sways with its front.
BACK_OFFSET = 0.00005
# Texels outside every island that the margin does not reach get a dark hair colour, in sRGB.
UNBAKED_HAIR = (0.20, 0.11, 0.05)
# Some texels of the shell and the cap need a new colour after the bake. These are the texels that no bake ray
# reached, and the texels whose ray passed through a gap in the sculpt's hair and caught the sculpt's skin.
# A texel caught skin when its blue is more than SKIN_BLUE_RED of its red and its red is above SKIN_RED, in
# sRGB. The sculpt's hair has a blue of about 0.25 of its red, and its skin about 0.45. Each such texel takes
# the colour and the roughness of the nearest texel of the shell or the cap that caught hair, in 3D. The
# nearest is found among at most NEAREST_SOURCES texels. Texels of the gold that no ray reached take the
# nearest baked gold in the same way. The same test works the other way on the ears. The sculpt painted dark hair
# onto its skin around each ear, and Astra's fourth review saw it as a brown dash above her left lobe and an angular
# patch above her right one. An ear texel that fails the skin test takes the colour and the roughness of the
# ear texels that pass it. Astra's fifth review still saw the angular patch, and a pale wedge inside the right ear.
# The fill had copied the single nearest texel, which leaves flat patches with sharp edges, and the dark shadows
# inside each ear had failed the test for their low red. On the ears the test is therefore the blue alone. A texel
# whose blue is at most SKIN_BLUE_RED of its red takes the mean of the EAR_FILL_NEAREST nearest texels that pass,
# weighted by the inverse square of their distance in 3D.
SKIN_BLUE_RED = 0.36
SKIN_RED = 0.35
EAR_FILL_NEAREST = 16
# The ears' normal map came out of the bake pointing into the ear on 6,525 texels of her right ear, about 12% of it,
# and on 238 texels of her left ear. These lie mostly along the upper rim at the back, where a ray from the cage can
# meet the far side of a fold first. Astra's sixth review saw a stray edge on that rim. An ear texel whose normal
# leans more than about 72 degrees from the surface, with its z below EAR_NORMAL_LEAST, takes the normal, the colour
# and the roughness of the EAR_FILL_NEAREST nearest good ear texels. Then each ear's colour is blurred. Astra saw a
# pointed patch with a sharp pale rim in her right ear's lower fold, and the bake had left sharp steps of colour there.
# A blur of about 1 mm in the texture, with a box of 4 texels on each side, twice, still left flat patches of 2 to
# 3 mm in the ear's colour. Astra's seventh review saw one of them as a small triangle with a pale rim above her right
# lobe. A blur of about 2 mm in the texture mixed the colours of
# islands that lie a few texels apart in the texture but do not meet on the ear, and it drew thin dark lines along her
# ear's rim and lobe. The ears have 471 small islands, so a blur kept inside each island made each island one flat
# colour, with steps at its edges. The ears' colour is therefore blurred over the ear's surface in 3D instead. Each
# ear's texels are summed into a grid of EAR_SOFTEN_CELL cells, the grid is blurred by a box of EAR_SOFTEN cells on
# each side, twice, and each texel takes the blurred colour at its own point. That spans about 1.5 mm on each side.
EAR_NORMAL_LEAST = 0.3
EAR_SOFTEN = 3
EAR_SOFTEN_CELL = 0.0005
# The gold's bake also caught the sculpt's hair where the hair overlapped the cuffs, and Astra's fifth review saw a
# dark nick on a ring from behind. Gold has green at 70% to 86% of its red. A gold texel whose green is under
# GOLD_GREEN_RED of its red and whose brightness is under GOLD_DARK is hair, and it takes the colour and the
# roughness of the nearest gold texel that passes that test.
GOLD_GREEN_RED = 0.62
GOLD_DARK = 0.25
NEAREST_SOURCES = 400000
# The ears. The original head's skin has no ears, because its opening for the hair runs past them, and the
# original hair carried them. The sculpt's face part holds both ears, outside the game skin. A triangle of the
# face part belongs to an ear when its middle lies more than EAR_OUTSIDE from the game skin, more than EAR_SIDE
# to the side of the skin's middle, and between EAR_BELOW below and EAR_ABOVE above the eyes (m). The choice
# then grows by EAR_GROW rings of the sculpt's faces, so that the ear reaches under the skin's edge and no crack
# shows. Each ear faces away from the head, sits EAR_SINK inside the sculpt surface, so the skin draws over the
# overlap, and is reduced to about EAR_TRIANGLES triangles.
EAR_OUTSIDE = 0.001
EAR_SIDE = 0.06
EAR_BELOW = 0.07
EAR_ABOVE = 0.05
EAR_GROW = 3
EAR_SINK = 0.0003
EAR_TRIANGLES = 1500
# The ear's grown root still lay about 0.1 mm from the game skin, so the two surfaces crossed each other along the
# join. Astra's fourth review saw the crossing as fine dotted lines in front of both ears. A point of an ear that
# lies less than EAR_FLANGE outside the game skin, or inside it by less than EAR_UNDER, moves along the skin's normal.
# A point on the skin goes EAR_UNDER inside it, and the move shrinks to nothing at EAR_FLANGE outside (m).
EAR_FLANGE = 0.0015
EAR_UNDER = 0.0008
# The sculpt's mesh is cut along its texture seams. Points closer than EAR_WELD are welded, so each ear is one
# piece. A piece is an ear when its middle lies more than EAR_BEHIND behind the eyes (m).
EAR_WELD = 0.00002
EAR_BEHIND = 0.04
# The cap must not cover an ear. Within EAR_MARGIN of an ear's outline, seen from the side, the cap's inner points
# move toward the head's middle until they lie EAR_CLEAR inside the ear's root (m).
EAR_MARGIN = 0.008
EAR_CLEAR = 0.003
# The skin's opening runs just in front of each ear, where the ear's root dips under the skin. Astra's fifth review
# saw a thin dark line there on both sides. The game showed the cap's hair through that crease, and the soft hairline
# shaded the skin along the opening's edge as if hair began there. The cap's texels within EAR_CAP_REACH of an ear
# are skin, as under the nape's arch. The opening's edge within that reach of an ear is bare skin to the soft
# hairline, so it casts no shadow of a hair's edge (m).
EAR_CAP_REACH = 0.003
GOLD_TRIANGLES = 1200
# The diagonal lock over her forehead and the roots of the fringe on her left temple stand 5 to 16 mm off the
# skin in the sculpt. In the game, the background showed through the gap, and the lock bowed out into a loop at
# her right temple. So the shell is laid down toward the forehead and the temples. A point more than HUG off the
# skin keeps HUG plus HUG_KEEP of the rest of its distance. The distances keep their order, so the two sides of
# a lock do not fold through each other, as they did when every point went to HUG. The area runs from HUG_LOW
# to HUG_HIGH above the eyes and reaches HUG_SIDE to each side of the head's middle. It covers skin whose normal
# points forward by at least HUG_FACING, and also the temples: skin that faces sideways, with a normal that
# points forward by at least TEMPLE_FACING, on points no further than TEMPLE_BEHIND behind the eyes. The ears
# start about 30 mm behind the eyes, so the temples stop in front of them. The pull fades out over HUG_FADE at
# the area's edges. It is full on points up to HUG_FULL off the skin and fades to nothing at HUG_NONE, so that
# the roll and the side sweep keep their volume (m).
HUG = 0.002
HUG_KEEP = 0.2
HUG_LOW = 0.012
HUG_HIGH = 0.08
HUG_SIDE = 0.085
HUG_FADE = 0.008
HUG_FACING = 0.3
TEMPLE_FACING = -0.2
TEMPLE_BEHIND = 0.025
HUG_FULL = 0.012
HUG_NONE = 0.02
# Astra's sixth and seventh reviews saw a small ledge in the hair's edge above her right brow. After the pull above,
# the shell's open edge on her right temple still stands 2 to 3 mm off the skin. The skirt closes that gap with a wall
# straight down onto the skin, and the wall's tapered end above the brow showed as the ledge. So on skin that faces
# sideways, where the sideways part of the skin's normal is at least TEMPLE_EDGE_SIDEWAYS, each point of the shell's
# open edge in the area of HUG is laid down to TEMPLE_EDGE_SINK inside the skin. Only points that lie over the skin,
# no more than TEMPLE_EDGE_MOST off it, move. The points one step in from the edge move TEMPLE_EDGE_INNER of the way
# to the same depth, so the lock thins out to its edge instead of ending in a wall. The move fades in over HUG_FADE
# from the area's limits, as the pull does (m). The move works only on her right temple, on the side of
# TEMPLE_EDGE_SIDE (+1 is her right). A test on both temples moved 41 points on her left temple, and it widened the
# strip of skin between two locks there, which Astra's sixth and seventh reviews had accepted as it was.
TEMPLE_EDGE_SIDEWAYS = 0.5
TEMPLE_EDGE_MOST = 0.004
TEMPLE_EDGE_SINK = 0.0002
TEMPLE_EDGE_INNER = 0.5
TEMPLE_EDGE_SIDE = 1.0
# A point counts as lying over the skin when the line from the nearest skin point to it is within this cosine of
# the skin's normal. Beside the edge of the skin's opening, the nearest skin point lies on that edge, to the side.
TEMPLE_EDGE_OVER = 0.8
# The owner asked for the diagonal lock across her forehead to go. In the sculpt it is about 45 small strand
# pieces in a band. The band's middle line runs through LOCK_LINE, two points given as (m to her left of the
# head's middle, m above the eyes); her left is -x. A loose piece of the sculpt's hair is deleted before anything
# is built from it when the middle of its box lies within LOCK_BAND of that line, between LOCK_X to each side,
# and when the whole box lies from LOCK_LOW to LOCK_HIGH above the eyes. Her left fringe's roots lie further out
# at the temple and stay.
LOCK_LINE = ((0.0388, 0.0403), (-0.033, 0.0671))
LOCK_BAND = 0.007
LOCK_X = (-0.040, 0.064)
LOCK_LOW = 0.025
LOCK_HIGH = 0.076
# The 4 mm grid fuses locks that hang close together, and the shell then spans the gap between them with a web.
# Astra's reviews saw such a web as a bar joining the two fine points on her left cheek. In the area of the locks
# in front of the ears, a face of the shell whose middle lies more than BRIDGE_GAP from the sculpt's hair is
# deleted. The area lies below BRIDGE_TOP above the eyes, further than BRIDGE_SIDE from the head's middle, and no
# further than TEMPLE_BEHIND behind the eyes (m).
BRIDGE_GAP = 0.002
BRIDGE_TOP = 0.02
BRIDGE_SIDE = 0.045
# Small loose pieces of the shell over the forehead and the temples showed in the game as a hook and a spike
# above her right temple. A piece smaller than WINDOW_PIECE (m²) is dropped when its middle lies in the area of
# HUG, from the eyes up to HUG_HIGH above them.
WINDOW_PIECE = 0.0003
# The shell's open edges are smoothed along their length, so that the edges of the broad locks run smoothly to
# the collar instead of breaking into hooks. Each pass moves an edge point EDGE_SMOOTH of the way toward the
# middle of its two neighbours on the edge, and then EDGE_UNSHRINK of the way back, so the edges do not shrink.
EDGE_PASSES = 8
EDGE_SMOOTH = 0.5
EDGE_UNSHRINK = -0.53
# Astra's fifth review still saw steps on the cheek edges of both broad locks, a short spur toward the jaw and a
# sideways tick on the longer fine point. The edges in the area of the sway's locks get EDGE_LOCK_PASSES more passes.
# A point where its edge turns back on itself, with less than EDGE_TIP between its two edge segments, is held, so
# that the points of the locks keep their length.
EDGE_LOCK_PASSES = 16
EDGE_TIP = math.radians(70)
# Astra's sixth review still saw a sudden change of slope on her left lock's cheek edge, short ticks toward the jaw
# and a step on her right lock. The probe showed that these lie on the outline of the shell's surface where it turns
# around the lock, and not on its open edges, so the edge smoothing never reached them. The shell's inner points in
# the locks' area get LOCK_SURFACE_PASSES passes of the same smoothing without shrinking, over their neighbours on
# the mesh. The open edges stay where they are. The smoothing fades out over LOCK_SURFACE_FADE inside the area's top
# and its sides (m). Ten passes moved points by up to 10 mm and made both locks visibly thinner, so the passes are
# few and no point moves further than LOCK_SURFACE_MOST (m). That is enough for the 1 to 2 mm steps and ticks.
# With 3 passes and at most 1.5 mm, Astra's seventh review still saw a small corner on the cheek edge of her left
# lock, where the shell's outline turns, so there are now 6 passes of at most 2 mm.
LOCK_SURFACE_PASSES = 6
LOCK_SURFACE_FADE = 0.005
LOCK_SURFACE_MOST = 0.002
# The centre division at the back of her head. Between the two tails, the shell within GROOVE_SIDE of the head's
# middle is pushed in toward the head's middle by up to GROOVE_DEPTH. The push is full on the middle line and
# fades with the square of the distance from it. The groove runs from GROOVE_ABOVE
# above the gold rings up to GROOVE_TOP above the eyes, and fades out over HUG_FADE at both ends (m).
GROOVE_SIDE = 0.018
GROOVE_DEPTH = 0.008
GROOVE_ABOVE = 0.012
GROOVE_TOP = 0.07
# The arch of the hairline at the nape. The original head shows the neck in an arch between the two tails, but the
# sculpt's hair ends in a level line there. Between the tails, within NAPE_SIDE of the head's middle, the shell's
# lower edge is raised by NAPE_RISE at the middle. The rise follows a quarter of a cosine wave out to NAPE_SIDE,
# and it fades to nothing over NAPE_BAND above the edge, so the hair above is pressed together rather than cut.
# A raised point moves straight up. If it then lies less than NAPE_CLEAR outside the head, it moves out along the
# head's normal to NAPE_CLEAR. The head here is the game skin with the cap over its opening. The sculpt's skull does
# not reach under the hair at the nape, and a push off it dragged the hair back down by about 13 mm. Sliding each
# point along the head at its own distance pulled the shell's two sides apart. The scalp cap's texels under the arch, from
# NAPE_MARGIN above the new edge downward, are painted as skin and brought to the head texture's tone (m). The
# sculpt has no skin there to bake from. The shell's triangles there are large, so each edge in that part is first
# cut into NAPE_CUTS + 1 pieces.
NAPE_CUTS = 3
NAPE_SIDE = 0.024
NAPE_RISE = 0.02
NAPE_BAND = 0.045
NAPE_CLEAR = 0.003
NAPE_MARGIN = 0.003
# The sculpt's hair does not end at one height. Beside her left cuff a block of hair hung about 12 mm lower than the
# hair beside her right cuff, and Astra's fifth review saw its square end below the arch. The hair is therefore
# measured in columns NAPE_COLUMN wide across the nape. In each column, the lowest point within NAPE_DEEP below the
# edge is lifted onto the arch, and the lift fades out over NAPE_BAND above that point. Out to NAPE_REACH beyond the
# arch's sides, a column's lowest point is lifted to the height of the arch's ends. Hair inside a cylinder of
# NAPE_RING_CLEAR around each gold ring's axis is the tail and does not move (m).
NAPE_COLUMN = 0.002
NAPE_DEEP = 0.02
NAPE_REACH = 0.006
NAPE_RING_CLEAR = 0.017
# The cap under the arch sloped forward at about 30 degrees from the upright neck below it, so the light fell on the
# two differently and the join showed as a hard line. The cap's faces there are cut into NAPE_CUTS + 1 pieces, and
# each cap point under the arch moves forward or back until the cap continues the neck. The neck's slope is measured
# on the skin from the opening's edge to NAPE_NECK below it. The move is full up to NAPE_MARGIN above the arch and
# fades out over a further NAPE_CAP_FADE. Hair that the cap would then come within NAPE_CLEAR_STILL of, or pass
# through, moves out along the head's normal even where the arch does not raise it (m).
NAPE_NECK = 0.008
NAPE_CAP_FADE = 0.012
NAPE_CLEAR_STILL = 0.001
# Hair that lies under the cap's lower edge beside the arch finds the cap's underside as the nearest part of the head.
# The outward normal there points down and back, and the push carried three points of the shell 4.5 mm down, below
# the hairline beside her left cuff, where they showed as a dark tooth in the back view. The push therefore never
# moves hair down. Its downward part is dropped, and where less than NAPE_PUSH_LEAST of the push's length is left, the
# hair moves straight back from the head's middle instead.
NAPE_PUSH_LEAST = 0.3
# The soft hairline below shades the skin along the opening's edge, where the hair met it. Under the arch the hair no
# longer reaches the edge, and that shade showed as a dark line across the neck. Where the arch lifts the hair more
# than NAPE_BARE above the edge, the edge gets no shade (m).
NAPE_BARE = 0.002
# The neck's skin ends at the opening's edge under the arch in a small ledge. For its last 1 to 2 mm the skin turns
# back from the upright neck, and on her right it also leans back at about 45 degrees over its last 6 mm. Those faces
# point 67 to 86 degrees below level, so the game's light from above leaves them dark. Astra's sixth review saw them
# as a short dark stroke across the neck in the back views and a faint smudge under the arch. Each skin point at the
# back of the neck from NAPE_NECK below the opening's edge up to the edge, and no more than NAPE_LEDGE_FRONT in front
# of the edge, moves forward onto the line of the neck when it lies behind it. The line runs through the neck at
# NAPE_NECK and at twice NAPE_NECK below the edge. The move is full under the arch and fades out over NAPE_REACH
# beyond its sides. The cap is built on the moved edge, so it follows (m).
NAPE_LEDGE_FRONT = 0.015
# The head texture still held the original game's painted hair on the back of the neck in two places. One is a patch
# beside her right gold ring, just outside the arch, which the hair hides from a level view. The closeups look at the
# nape from a little lower, and Astra's sixth review saw it there as a dark wedge. The other is a short dark tick under
# the arch. On the back of the neck, out to NAPE_SPOT_SIDE beyond the arch's sides and from NAPE_SPOT_BELOW below the
# old hair's edge up to NAPE_SPOT_ABOVE above the top of the arch, every skin texel darker than HAIRLINE_SPOT_DARK of
# the neck's tone is drawn to that tone, as the dark spots above the forehead are (m). The neck's tone is the median
# of the brighter half of the HAIRLINE_SPOT_SOURCES nearest texels of the neck.
NAPE_SPOT_SIDE = 0.012
NAPE_SPOT_BELOW = 0.02
NAPE_SPOT_ABOVE = 0.005
# Astra's seventh review still saw a thin bright lip and a fine line across the nape in the views from below, where
# the neck's skin meets the scalp cap under the arch. The skin and the cap are separate meshes, so each has its own
# normals at the join, and the light falls on the two differently. At the middle, the skin's last row of points
# tilted 33 degrees down from the neck. 15 mm to the side, the skin's last point tilted 12 degrees up while the cap
# tilted 6 degrees down. So near the join both meshes are given the neck's own normal. Only the normals change, not
# the points. The neck's normal at each point of the opening's edge is the mean normal of the skin points within
# NAPE_NORMAL_REACH of the spot twice NAPE_NECK below that point, counting only skin points more than
# NAPE_NORMAL_FADE from the edge. It is then averaged along the edge over NAPE_NORMAL_REACH. Each point of the skin
# and the cap within NAPE_NORMAL_FULL of the edge takes that normal in full. Further out the share fades along a
# smooth step to nothing at NAPE_NORMAL_FADE. The skin's opening has a point only every 8 to 12 mm across the nape,
# and the skin's next row lies 6 to 7 mm below the edge, so the full share reaches that row. A normal turns toward
# the neck's normal along the arc between the two. The change is full under the arch and out to NAPE_REACH beyond
# its sides, and it fades out over a further NAPE_REACH. The edge is sampled every NAPE_NORMAL_STEP (m).
NAPE_NORMAL_REACH = 0.008
NAPE_NORMAL_FULL = 0.007
NAPE_NORMAL_FADE = 0.012
NAPE_NORMAL_STEP = 0.0005
# The tips of the tails. Each tail of the sculpt ends in a long main point and a shorter point beside it. Below each
# gold ring, the tail's middle line runs from the ring's centre to the main point. From TIP_FROM of the way along
# it, no point of the shell or the cards may lie further from that line than a narrowing limit. The limit starts at
# the TIP_SPREAD percentile of the distances measured there, and it shrinks to nothing at the main point with the
# power TIP_POWER of the share of the length left. A point outside the limit is moved in to it, so the short point
# joins the main taper.
TIP_FROM = 0.55
TIP_SPREAD = 90
TIP_POWER = 0.9
# That limit left the short point inside it, with a notch above it, and Astra's fifth review still saw both tails
# fork. The tip is therefore cut into TIP_BINS steps along its length, and the distances are measured from the
# tail's own curved middle line instead: the mean of the tip's points in each step, smoothed, and ending at the main
# point. Around that line the tip is also cut into TIP_SECTORS sectors. In each sector, the outline may not widen
# again below a narrower step. A test with only the sectors around the straight line left both forks as they were,
# because the tail curves away from that line. A test build with the curved line still showed a fork in each profile.
# The game-ray probe, with the solid hair of her two sides drawn in two colours, then showed that each tail ends in
# one point. The shorter point in each profile is the far tail, which the camera's perspective shows in front of the
# near one.
TIP_SECTORS = 12
TIP_BINS = 16
# The skin baked from the sculpt onto the ears and the nape arch is brought to the head texture's tone. The texels
# of each piece within SKIN_JOIN of the head's skin are compared with the skin texels nearest to them. The whole
# piece takes the ratio of the two colours' medians, and near the join it also takes the remaining difference,
# the median over SKIN_JOIN_SOURCES join texels, fading out over SKIN_JOIN_FADE from the join (m). A skin sample
# darker than SKIN_JOIN_DARK in brightness does not count. At the edge of the skin's opening the nearest skin point
# lies on the edge of its texture island, and half of those samples read the dark border around the island.
SKIN_JOIN_DARK = 0.2
# A skin sample darker than SKIN_JOIN_RELATIVE of the median brightness of its piece's samples does not count either,
# so that a dark spot of the head texture at the join is not carried onto the piece.
SKIN_JOIN_RELATIVE = 0.85
SKIN_JOIN = 0.003
SKIN_JOIN_SOURCES = 24
SKIN_JOIN_FADE = 0.01
# Under the front of the roll, the shell's open edge hangs off the forehead, and the game showed the dark inside
# of the roll through the gap. A band of faces, the skirt, closes it. It runs from each open edge of the shell in
# the forehead area that lies more than SKIRT_LEAST off the skin or the scalp cap, straight down onto the nearer
# of the two, to SKIRT_SINK inside it (m). The forehead area is the one of HUG, up to SKIRT_HIGH above the eyes.
# At 3 mm the gaps of 2.2 to 2.8 mm at the root of her left fringe stayed open, and from her left side the game
# showed the room through the hollow under the roll.
SKIRT_LEAST = 0.0015
# An edge with one end at least SKIRT_LEAST off the skin gets a skirt piece too. Its other end gets a foot of its
# own when it lies more than SKIRT_TOUCH off the skin. Otherwise the piece is a triangle from that end (m).
SKIRT_TOUCH = 0.0008
SKIRT_HIGH = 0.11
# The feet first lay 0.5 mm off the skin. Astra's fifth review saw two grey marks beside her left fringe from her
# front right, and the probe showed rays that passed between the skirt and the skin at the head's outline and
# reached the room. Each foot now lies SKIRT_SINK inside the skin or the cap (m).
SKIRT_SINK = 0.0005
# The skirt stopped at HUG_LOW above the eyes and at HUG_SIDE to the side, and its square end showed as a tab above
# her right brow. Within SKIRT_TAPER of those limits a foot lies only part of the way down, in proportion, so that the
# skirt tapers to nothing (m).
SKIRT_TAPER = 0.008
# The underside of the roll. From the front, the game shows the cap's front and the skirt between the forehead and
# the roll. Their bake caught little of the sculpt's hair, and the fill from single nearest texels left flat panels
# and a pale wedge there, which Astra's fifth review saw. Each texel of the cap or the skirt in the forehead area,
# from UNDERSIDE_BELOW below HUG_LOW up to HUG_HIGH and no more than CAP_FRONT[1] behind the eyes, is redone. It
# takes the mean colour of the UNDERSIDE_NEAREST nearest texels of the shell that caught hair, weighted by the
# inverse square of their distance. That colour is then shaded by the dense strips of the strand sheet, so that
# streaks run up from the hairline. The strands lie over a gap at UNDERSIDE_GAP of their brightness, and the pattern
# is averaged into cells of UNDERSIDE_CELL a side, because the cap has only about 0.65 texels per millimetre. The
# middle 80% of one strip spans STREAK_WIDTH around the head, at UNDERSIDE_RADIUS from its middle, and 80% of
# STRIP_LENGTH in height. The shade, the pattern's ratio to its mean, is held within UNDERSIDE_RANGE. These texels
# get a flat normal (m).
UNDERSIDE_BELOW = 0.004
UNDERSIDE_NEAREST = 32
UNDERSIDE_GAP = 0.5
UNDERSIDE_CELL = 0.0008
UNDERSIDE_RADIUS = 0.08
UNDERSIDE_RANGE = (0.5, 1.6)
# Astra's sixth review still saw the underside as a separate dark band, with the strands above it bending into a row
# of sharp zigzags along its top. The zigzags were the shell's own baked strands, which curl under the roll in the
# sculpt, against the straight streaks of the underside. The shell's texels within UNDERSIDE_BLEND of the underside now
# blend into the same fill, fully at the underside and not at all at UNDERSIDE_BLEND, along a smooth step (m). The
# fill's colour comes only from the shell's texels beyond that reach, so that the band takes the tone of the roll
# above it instead of the dark underside of the sculpt's roll. At the middle of her forehead the roll's edge lies
# about 85 mm above the eyes, above the zone's top at HUG_HIGH, so the test after that review still showed the
# zigzags there. The skirt is always part of the underside, so its texels in the forehead area now count at any
# height, and the shell's texels within UNDERSIDE_BLEND of them blend too. Astra's seventh review then saw a curved
# row of short bright strokes at the top of the underside, at the middle of the roll. That row was the cap's front
# between HUG_HIGH and the skirt's top, 86 mm above the eyes, which still had its old fill. The cap's texels in the
# forehead area now count up to the skirt's top as well.
UNDERSIDE_BLEND = 0.006
# Astra's fifth review saw a warm streak above her left temple end in a hard edge, and a nearby streak break into
# short dashes. The streaks are bright locks in the shell's texture, and cards that lie over them cut them with their
# edges. Where a card lies within STREAK_CARD_REACH of the shell, the shell's texels brighter than the median of the
# shell's hair keep only STREAK_KEEP of their excess brightness, so that the cards carry the highlights there. The
# test runs on every STREAK_GRID-th texel in both directions and spreads to the texels between (m).
STREAK_CARD_REACH = 0.002
STREAK_KEEP = 0.5
STREAK_GRID = 4
# The centre division at the back of her head is the shell's groove, pressed in out of the bake's reach, between
# the roots of the cards. Its texels took single nearest texels, and Astra's fifth review saw short angular ends and
# square changes of colour down it. The groove's texels that did not catch hair, within GROOVE_SIDE of the middle,
# get the same smooth colour and streaks as the underside of the roll. Here the streaks run out sideways from the
# middle line, the way the hair is drawn toward each tail.
# The strand direction: how many points read it, the box blurs of the gradient and the tensor (pixels, each run
# twice), how far the averaging reaches (m), how often it runs, and how many points a query blends.
FLOW_SAMPLES = 30000
FLOW_BLUR = (1, 4)
FLOW_REACH = 0.005
FLOW_ROUNDS = 2
FLOW_NEIGHBOURS = 8
FLOW_LEAST = 0.3
# The guide curves (m and radians).
SEPARATION = 0.006
STOP_NEAR = 0.0025
STEP = 0.0025
LONGEST = 0.12
SHORTEST = 0.018
MOST_TURN = math.radians(30)
TRACK_LIFT = 0.0005
LEAVE = 0.004
# A guide curve must not jump across a gap from one lock to the next. A step stops the curve when the middle of
# the step lies more than GAP_MIDDLE off the shell, or when the shell's normal turns by more than the angle whose
# cosine is JUMP_NORMAL within one step. Astra's second review saw a strand bridging the two fine points of her
# left fringe.
GAP_MIDDLE = 0.0012
JUMP_NORMAL = 0.5
# Each card's curve is smoothed CURVE_PASSES times after it is resampled, with its two ends held, and laid back
# onto the shell. Without this the tips of the hanging cards ended in kinks and zigzags.
CURVE_PASSES = 4
# A card whose curve turns by more than CARD_BEND (radians) over two of its pieces is dropped. At the roots of her
# left fringe, cards turned from the sideways sweep into the fall within 12 mm and stood out as broad flaps.
CARD_BEND = math.radians(60)
# The cards: the length of each piece along a card, the width range, how much of the width the tip keeps for a
# card that lies on the head and for one that hangs, the lift at root and tip, and the length that one strip of
# the strand sheet spans (m).
CARD_SEGMENT = 0.006
CARD_WIDTH = (0.007, 0.010)
# The width that the middle 80% of a dense strip spans in the streaks of the roll's underside and the centre
# division (m).
STREAK_WIDTH = 0.8 * sum(CARD_WIDTH) / 2
TIP_WIDTH = 0.6
# A card's root also narrows, to ROOT_WIDTH of its width at the root and to its full width ROOT_LENGTH along it
# (m). Square roots showed as light patches where the cards from both sides meet down the back of her head. The
# strand sheet fades out at each strand's tip but not at its root, so at 40% of the width the roots still showed
# as short square ends along the centre division and as warm streaks that stop in a step above her left temple.
ROOT_WIDTH = 0.12
ROOT_LENGTH = 0.02
HANGING_TIP_WIDTH = 0.35
CARD_LIFT = (0.0004, 0.0015)
HANGING_LIFT = (0.0004, 0.0025)
# A card must not stick out past the edge of the shell under it. Where a card's edge lies more than CARD_OVERHANG
# further from the shell than the card's lift, the card narrows there by CARD_NARROW at a time, down to
# CARD_LEAST_HALF from its middle (m). Astra's first review saw stray strips between the two fine points of her
# left fringe, where cards wider than the points hung out beside them.
CARD_OVERHANG = 0.0015
CARD_NARROW = 0.75
CARD_LEAST_HALF = 0.001
# No card lies on the forehead or the temples. The shell's baked strands show there, and the cards' ends showed
# in the game as square steps, short teeth and pointed tabs along the hairline. A card that does not hang is
# dropped when at least FRONT_SHARE of its points lie in the front area: from FRONT_LOW to FRONT_HIGH above the
# eyes, up to HUG_SIDE to each side of the head's middle, and no further than TEMPLE_BEHIND behind the eyes (m).
FRONT_SHARE = 0.6
# A card that does not hang is also dropped when any of its points lies within CLASP_CLEAR of the gold clasp on her
# crown (m). Astra's third review saw a card cross the clasp and stand above the crown. A card squeezed to its
# narrowest width at THREAD_SHARE or more of its points is dropped too, because it shows as a loose thread.
CLASP_CLEAR = 0.004
THREAD_SHARE = 0.4
# In the locks in front of the ears, a card whose points lie a median of less than CARD_EDGE_CLEAR from the shell's
# open edge is dropped (m). Such cards ran along the edges of the two fine points on her left cheek and stood past
# the broad left lock's back edge, and Astra's fourth review saw them as loose threads, a loop and a hook. A card
# counts as one of the locks when at least half of its points lie in the area of the sway's locks: below LOCK_TOP
# above the eyes, more than LOCK_SIDE to the side of the head's middle, and in front of LOCK_FRONT.
CARD_EDGE_CLEAR = 0.003
# A card in the locks ends at its first point past its root that is squeezed to its narrowest width, or that lies
# within CARD_EDGE_CLEAR of the shell's open edge. The locks sway, so most of their cards hang. There the lock has become too thin to hold it,
# and past that point the card ran on as a thin thread beside the shorter point on her left cheek. A card that would
# keep fewer than CARD_KEEP points is dropped.
CARD_KEEP = 3
# Astra's seventh review saw a broken thread beside the shorter fine point on her left cheek, a small spur toward the
# longer point, and a short strand that curled away from the back edge of the broad left lock. The thread is a card
# that runs over the fine points. The spur and the curl are short cards of 5 points each. So a card in the locks
# with fewer than LOCK_CARD_POINTS points is dropped. A card in the locks whose points lie, for the most part, less
# than FINE_BEHIND behind the eyes is dropped too, because only the two fine points reach that far forward, and
# they are too narrow to hold a card. The other cards of the locks lie at least 22 mm behind the eyes (m).
LOCK_CARD_POINTS = 6
FINE_BEHIND = 0.012
FRONT_LOW = 0.0
FRONT_HIGH = 0.065
STRIP_LENGTH = 0.08
STRIPS = 8
DENSE_STRIPS = (0, 1, 2, 3)
CLUMP_STRIPS = (4, 5)
WISP_STRIPS = (6, 7)
WISP_SHARE = 0.2
STRIP_MARGIN = 6 / 256
# The sway. A tail sways below its gold ring, over this length (m). A lock in front of the ear sways below this
# height above the eyes and over this length (m), where it stands at least this far from the skin.
TAIL_LENGTH = 0.09
TAIL_REACH = 0.045
LOCK_TOP = 0.02
LOCK_LENGTH = 0.09
LOCK_OFF_SKIN = 0.004
LOCK_FRONT = -0.005
LOCK_SIDE = 0.045
SWAY_ROOT = 0.97
SWAY_TIP = 0.86
SWAY_FREE = 0.05
# A point of the locks that lies within LOCK_OFF_SKIN of the skin is held, so that the sway never pushes it into the
# cheek. Each point used to take that test alone. Near the tip of the longer point on her left cheek, held points
# then lay among points that swayed by up to 3.5 mm, and Astra's fourth review saw that tip flare and pinch in the
# talking blink. Each point of the locks now takes the share of the points within LOCK_SMOOTH of it that pass the
# test (m). The lock's freedom is scaled by that share, so the sway fades in smoothly across the lock.
LOCK_SMOOTH = 0.008
# The tails must stay inside their gold rings. Within a ring's height, every point of hair that lies outside the
# ring's inner side, and within CUFF_REACH of it, moves in toward the ring's axis until it lies CUFF_INSIDE inside
# the inner side. The inner side is the CUFF_INNER percentile of the gold's distances from the axis. For CUFF_BELOW
# above and below the ring, the hair may flare out again, CUFF_FLARE m outward for each m along the axis (m and
# percent).
CUFF_BELOW = 0.008
CUFF_FLARE = 1.0
CUFF_REACH = 0.015
CUFF_INSIDE = 0.0008
CUFF_INNER = 5
# The inner side is measured in slices CUFF_SLICE tall that hold at least CUFF_SLICE_POINTS points of gold, and runs
# straight between them. Within the ring's height, a point of hair up to CUFF_SNAP inside the inner side also moves
# out onto it, so that the narrow bands sit on the hair instead of standing off it (m). Astra's third review saw
# skin through the gap between the narrow bands and the hair. The rings are not round, and Astra's fourth review
# still saw skin between the narrow bands' ends and the hair. So each slice is also split into CUFF_SECTORS
# sectors around the axis. A sector with at least CUFF_SECTOR_POINTS points of gold has its own inner side, and the
# inner side runs smoothly between sectors. A sector with fewer points takes its slice's inner side.
CUFF_SLICE = 0.0015
CUFF_SLICE_POINTS = 20
CUFF_SNAP = 0.008
CUFF_SECTORS = 16
CUFF_SECTOR_POINTS = 4
# Astra's fourth review still saw the narrow bands stand past the hair at the tail's edge, with skin between their
# ends. The painted cuff has one smooth outline with the bands on it. So within a ring's height the hair reaches out
# to CUFF_FLUSH inside the gold's outer side, the CUFF_OUTER percentile of the gold's distances from the axis in
# each slice and sector. Between the bands, where a slice holds too little gold, that outer side runs straight from
# band to band (m and percent). At 2 mm inside, the bands' ends still stood past the hair at the tail's edge.
CUFF_FLUSH = 0.0006
CUFF_OUTER = 98
# Astra's fifth review saw a brown patch of hair over the top ring of her right cuff. The slices and sectors had
# measured that thin ring's outer side too far out. Last, each point of hair within a cuff's height takes the
# CUFF_NEAREST nearest points of gold that lie within CUFF_LEVEL of its own height along the axis. It may then lie
# no further from the axis than the furthest of them, less CUFF_FLUSH (m).
CUFF_NEAREST = 8
CUFF_LEVEL = 0.001
# A test build still showed the patch. It was a card that runs into the ring from above. Its last point above the
# ring lay out on the widening hair, so the card's face from there to its first point inside crossed the top ring.
# A point of a card within CUFF_CARD_HOLD above or below a ring does not widen out, so the face stays inside (m).
# A second test build still showed the patch. The fit pushes the hair within a ring's height out onto the bands' outer
# side, so that the bands sit on the hair, and it had pushed one card out to 16.6 mm from the axis, between two bands
# that lie 13.5 mm from it. A card's points within a ring's height now lie under the ring's inner side, and the fit
# never pushes them out. The shell carries the outline there.
CUFF_CARD_HOLD = CARD_SEGMENT
DISPLACEMENT, PERIOD, TIGHTNESS = 0.035, 3.0, 1.0
# The bake (m, pixels).
CAGE = 0.004
REACH = 0.010
GROW = 16
PACK_MARGIN = 0.004
# The ears are skin among dark hair on the sheet. Packed among the hair's islands, 8 texels from them, their edges
# took the hair's colour at the smaller sizes the game draws at a distance. Astra's fourth review saw that as
# dotted rims, specks and a fine line in front of each ear. The ears are packed on their own into the lower right
# corner of the top half, EAR_SHARE of the sheet wide, and the rest of the top half keeps EAR_GAP clear of it.
EAR_SHARE = 0.16
EAR_GAP = 0.01
# The smart projection lays each group of faces that face about the same way flat in one island. In a fold of her
# right ear, it laid three faces over faces of the fold's deeper layer, 8 to 10 mm away, over 313 texels. Those
# texels hold one colour for two places, so the fold showed the deeper layer's darker colour as a small triangle,
# and in earlier rounds as a pale ridge. Astra's sixth and seventh reviews saw it above her right lobe. Before
# packing, every pair of ear faces whose texture areas overlap by more than EAR_OVERLAP_SHARE of the smaller one is
# found, and one face of each pair moves into its own island. The packing then gives it room of its own.
EAR_OVERLAP_SHARE = 0.01
METAL_ROUGHNESS = 0.3
# The cavity is softened as game_paint.py softens the body's, because kjk multiplies all diffuse light by it.
# Astra's second review asked for more difference between the lit ridges and the shadowed roots, so the cavity
# keeps 80% of its depth down to a floor of 0.4.
CAVITY_FLOOR = 0.4
CAVITY_KEEP = 0.8
# Astra's second review measured the hair in the game about one third too bright and a little too orange next to
# the approved sheets. The hair's colours (not the gold's or the ears') are multiplied by HAIR_DARKEN in sRGB and
# then moved HAIR_GREY of the way toward their own grey.
HAIR_DARKEN = 0.67
HAIR_GREY = 0.15
# Astra's third review found the lit ridges too dim after that. So the factor grows with a texel's brightness: a
# texel at the median brightness of the hair gets HAIR_DARKEN, and a brighter texel gets HAIR_DARKEN times its
# brightness over the median to the power HAIR_CONTRAST - 1, within HAIR_DARKEN_RANGE. A texel brighter than the
# median also keeps more of its colour, and one twice as bright is not greyed at all.
HAIR_CONTRAST = 1.5
HAIR_DARKEN_RANGE = (0.45, 1.0)
# The sculpt's painted hairline baked onto the skin as a flat brown band, 2 to 4 mm wide, wherever the shell's
# edge stops short of it. Astra's fourth review saw it as a flat strip under the strands at her right temple. The
# hair step evens the skin's colour next to the hair. A skin texel counts as covered when no camera sees it. The
# cameras look from HAIRLINE_AROUND directions around the head, level and HAIRLINE_RAISED degrees from above. A
# camera sees a texel when its direction lies more than HAIRLINE_FACING (as a cosine) off the skin's surface and a
# ray from the texel toward it meets nothing of the shell, the skirt, the cap or the gold within HAIRLINE_REACH
# (the ears do not count). The skin's opening under the hair counts as covered too, because the cap's hair begins
# there. An uncovered texel within HAIRLINE_BAND of a covered one takes the tone of the
# uncovered skin from HAIRLINE_CLEAN[0] to HAIRLINE_CLEAN[1] away from the hair, as the median of its
# HAIRLINE_SOURCES nearest texels there. Texels there darker than HAIRLINE_DARK of their median brightness do not
# count, because the tail of her right eyebrow lies in that ring at the temple and darkened the tone. The texel
# keeps only its fine detail, its difference from the mean of the skin texels within HAIRLINE_DETAIL texels of it
# on the full sheet. That is about 1.3 mm on the face, so pores stay, and streaks and smudges of the painted hair
# go. Right at the hair's edge the tone is darkened by HAIRLINE_SHADE, a soft shadow that fades over the band. The
# change fades out over HAIRLINE_FADE beyond the band. Only the skin from HAIRLINE_LOW below the eyes upward is
# measured, on a grid of HAIRLINE_GRID texels a side (m).
HAIRLINE_AROUND = 8
HAIRLINE_RAISED = 30.0
HAIRLINE_FACING = 0.15
HAIRLINE_REACH = 0.15
HAIRLINE_BAND = 0.004
HAIRLINE_FADE = 0.0015
HAIRLINE_CLEAN = (0.006, 0.010)
HAIRLINE_SOURCES = 48
HAIRLINE_DARK = 0.75
HAIRLINE_SHADE = 0.08
HAIRLINE_LOW = 0.03
# The cameras of the cover test look along parallel lines, but the game's cameras look from a point. Between two locks
# on her left cheek, the top of a strip of skin counted as covered and kept its painted dark hair, and Astra's sixth
# review saw a straight shadow across the strip from her front left. A covered texel within HAIRLINE_COVER_GROW of
# skin that is not covered is evened as if it lay right at the hair's edge (m). Astra's sixth review also saw the
# shade at her right temple as a mark, so the shade at the hair's edge was lowered from 15% to 8%.
HAIRLINE_COVER_GROW = 0.003
# Since the cap under the arch follows the neck's slope, a few spots of the head's skin poke through it, and a test
# build showed them as a dark mark and dark dashes under the arch. That skin still carried the sculpt's painted hair,
# because the hair covered it before the arch. Every skin texel within HAIRLINE_BARE_REACH of a bare stretch of the
# opening's edge under the arch, covered or not, is evened like the skin next to the hair, in full and with no shade.
# Its tone is the median of the nearest skin beyond the band, which under the arch is the neck. A first try evened
# only the covered texels there. The visible skin beside them then lay too far from any cover to count as next to the
# hair, and the painted band along the edge came back. The same rule along the ears' stretches of edge brightened her
# right ear by 12% to 18% through the ears' tone match, so it holds under the arch only (m).
HAIRLINE_BARE_REACH = 0.006
# Behind the ears, more than HAIRLINE_BEHIND behind the eyes, the measured skin reaches HAIRLINE_BACK_LOW below the
# eyes, so that it takes in the nape under the arch. The mouth and the chin stay outside it (m).
HAIRLINE_BEHIND = 0.07
HAIRLINE_BACK_LOW = 0.1
HAIRLINE_GRID = 1024
HAIRLINE_DETAIL = 6
# Astra's fifth review saw a fine line above the smudge at her right temple, from her front right. It was a light
# streak of the painted hair, narrow enough to pass as fine detail. The pores of clean skin on her forehead differ from
# their mean by less than 0.025 on a scale of 0 to 1. The kept detail is held to HAIRLINE_DETAIL_MOST either way.
HAIRLINE_DETAIL_MOST = 0.025
# Dark spots of the painted hair also lie further out. Astra's fourth review saw a short brown smudge on her right
# temple, where the band's change fades out. From the band's outer side up to HAIRLINE_SPOT_REACH from the hair, and
# only more than HAIRLINE_SPOT_ABOVE above the eyes so that the eyebrows stay, a texel darker than HAIRLINE_SPOT_DARK
# of the nearby clean tone is drawn to that tone, at least as strongly as the band would draw it. The change is full
# when the texel is a further HAIRLINE_SPOT_SOFT of the tone darker (m and shares of brightness). The sculpt painted a
# shadow along her right hairline that fades out over about 20 mm, so the clean skin there is itself dark. The spot's
# tone is therefore the median of the brighter half of the HAIRLINE_SPOT_SOURCES nearest clean texels. A first try
# with the median of all of them, and a limit of 95%, changed the smudge's brightness by less than 2%. After that,
# Astra's fifth review still saw the smudge. It was 7% darker than the skin beside it and changed by only about a
# quarter, so the change is now full at 3% below the limit instead of 6%.
# The texels around the skin's islands then take the islands' new colours, HAIRLINE_GUTTER texels deep. The game
# draws the head at a distance with smaller copies of the texture, which blend those texels into the islands' edges.
# The skin's opening runs just in front of each ear, and its old dark border showed there as a dotted line.
HAIRLINE_GUTTER = 16
HAIRLINE_SPOT_REACH = 0.02
HAIRLINE_SPOT_ABOVE = 0.03
HAIRLINE_SPOT_DARK = 0.95
HAIRLINE_SPOT_SOFT = 0.03
HAIRLINE_SPOT_SOURCES = 192
# Measuring the spot's tone for every texel made this step take 580 seconds instead of 62. The tone is measured once
# for each patch of HAIRLINE_SPOT_PATCH by HAIRLINE_SPOT_PATCH texels of the grid, which is 16 by 16 texels of the
# full texture.
HAIRLINE_SPOT_PATCH = 4
# The dark spots are found on the grid, where a grid texel at the edge of the old painted hair mixes hair and skin and
# often counts as light enough. The change then fades out over the last few texels of the paint, which keep part of
# their dark colour. At her right temple that left a ramp that darkened toward the paint's edge and then a step of 28
# levels of brightness to the untouched skin, and Astra's sixth review saw it as a fine line. After the change, every
# changed texel of the full texture that is still darker than HAIRLINE_FINAL_DARK of its target tone moves toward that
# tone, by its lack of brightness over HAIRLINE_SPOT_SOFT of the tone. The move is scaled by twice the change's own
# strength, up to the whole move. A first test without that scale also moved texels that the change had barely
# touched, and it wiped the eye shadow off both upper lids. The pass therefore also works only more than
# HAIRLINE_SPOT_ABOVE above the eyes, as the dark spots do.
HAIRLINE_FINAL_DARK = 0.97
# Astra's sixth and seventh reviews still saw a short, blunt mark on the skin of her right temple. The sculpt painted
# a shadow along her right temple's hairline, about 15 mm wide, and the clean ring at HAIRLINE_CLEAN lies inside it.
# The band and the dark spots there took the shadow's own tone, so the shadow stayed and ended in a blunt edge, beyond
# which the skin is about 30% brighter. On the temples, the band and the dark spots now take their tone from the clean
# ring at HAIRLINE_TEMPLE_CLEAN instead. The temples are the skin whose normal's sideways part is at least
# TEMPLE_EDGE_SIDEWAYS, more than HUG_LOW above the eyes and no more than TEMPLE_BEHIND behind them. The far ring's
# share of the tone rises from nothing to full over HAIRLINE_TEMPLE_TURN of that sideways part, centred on
# TEMPLE_EDGE_SIDEWAYS, and over HUG_FADE inside the height and the depth limits, so that the band has no seam (m).
# The first test used only the normal to find the temples. High on the forehead, the skin's large faces under the
# hair have flat normals that tilt sideways by different amounts, so the change acted on some faces and not on their
# neighbours. That left darker triangles along the top of her forehead's hairline, 20 to 31 mm from the middle and
# about 60 mm above the eyes. The far ring's share therefore also rises from nothing at HAIRLINE_TEMPLE_SIDE[0] from
# the middle to full at HAIRLINE_TEMPLE_SIDE[1]. The painted shadow lies 46 to 57 mm from the middle (m).
HAIRLINE_TEMPLE_CLEAN = (0.016, 0.024)
HAIRLINE_TEMPLE_TURN = 0.2
HAIRLINE_TEMPLE_SIDE = (0.036, 0.044)


def world_vertices(obj: bpy.types.Object) -> np.ndarray:
    co = np.empty(len(obj.data.vertices) * 3)
    obj.data.vertices.foreach_get("co", co)
    m = np.array(obj.matrix_world)
    return co.reshape(-1, 3) @ m[:3, :3].T + m[:3, 3]


def loop_triangles(mesh: bpy.types.Mesh) -> tuple[np.ndarray, np.ndarray]:
    mesh.calc_loop_triangles()
    verts = np.empty(len(mesh.loop_triangles) * 3, dtype=np.int64)
    mesh.loop_triangles.foreach_get("vertices", verts)
    loops = np.empty(len(mesh.loop_triangles) * 3, dtype=np.int64)
    mesh.loop_triangles.foreach_get("loops", loops)
    return verts.reshape(-1, 3), loops.reshape(-1, 3)


def open_edge_tree(obj: bpy.types.Object, step: float = 0.001) -> KDTree:
    """A tree of points every `step` along the open edges of a mesh, in world space."""
    co = world_vertices(obj)
    count = {}
    for poly in obj.data.polygons:
        for key in poly.edge_keys:
            count[key] = count.get(key, 0) + 1
    points = []
    for (a, b), n in count.items():
        if n == 1:
            pieces = max(1, int(np.linalg.norm(co[b] - co[a]) / step))
            points += [co[a] + (co[b] - co[a]) * (k / pieces) for k in range(pieces + 1)]
    tree = KDTree(max(1, len(points)))
    for i, q in enumerate(points):
        tree.insert(q, i)
    tree.balance()
    return tree


def tree_of(obj: bpy.types.Object) -> BVHTree:
    co = world_vertices(obj)
    tris, _ = loop_triangles(obj.data)
    return BVHTree.FromPolygons(co.tolist(), tris.tolist())


def load_part(detail: Path, name: str) -> bpy.types.Object:
    with bpy.data.libraries.load(str(detail)) as (src, dst):
        dst.objects = [name]
    part = dst.objects[0]
    bpy.context.scene.collection.objects.link(part)
    return part


def without_metal(obj: bpy.types.Object) -> int:
    """Set the metalness of every Principled BSDF of the object to 0, and return how many changed.

    Cycles bakes the diffuse colour of a metal surface as black, because a metal has no diffuse light. The
    sculpt's gold has a metalness of 1, so its colour bake came out black. The gold's metalness goes into the
    roughness and metalness map separately.
    """
    changed = 0
    for slot in obj.material_slots:
        mat = slot.material
        if mat is None or not mat.use_nodes:
            continue
        for node in mat.node_tree.nodes:
            if node.type != "BSDF_PRINCIPLED":
                continue
            socket = node.inputs["Metallic"]
            if socket.links or socket.default_value != 0.0:
                changed += 1
            for link in list(socket.links):
                mat.node_tree.links.remove(link)
            socket.default_value = 0.0
    return changed


def ear_pieces(face_src: bpy.types.Object, skin_tree: BVHTree, middle_x: float, eye_y: float,
               eye_z: float) -> tuple[bpy.types.Object | None, dict]:
    """Copies of the sculpt's two ears in world space, reduced, and the place of each ear."""
    import bmesh
    mesh = face_src.data.copy()
    obj = bpy.data.objects.new("hair-ears", mesh)
    bpy.context.scene.collection.objects.link(obj)
    obj.matrix_world = face_src.matrix_world.copy()
    with game_bake.edit([obj]):
        bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    n = len(mesh.polygons)
    centres = np.empty(n * 3)
    mesh.polygons.foreach_get("center", centres)
    centres = centres.reshape(-1, 3)
    near = ((np.abs(centres[:, 0] - middle_x) > EAR_SIDE) & (centres[:, 2] > eye_z - EAR_BELOW)
            & (centres[:, 2] < eye_z + EAR_ABOVE))
    picked = np.zeros(n, dtype=bool)
    for i in np.nonzero(near)[0]:
        loc = skin_tree.find_nearest(Vector(centres[i]))[0]
        picked[i] = loc is None or (Vector(centres[i]) - loc).length > EAR_OUTSIDE
    info: dict = {"faces_outside_the_skin": int(picked.sum())}
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bm.faces.ensure_lookup_table()
    for _ in range(EAR_GROW):
        grown = picked.copy()
        for i in np.nonzero(picked)[0]:
            for v in bm.faces[i].verts:
                for f in v.link_faces:
                    grown[f.index] = True
        picked = grown
    # Which way the face part's normals point: away from the head's middle, or into it.
    bm.normal_update()
    head_middle = centres.mean(0)
    facing = np.mean([bm.faces[i].normal.dot(bm.faces[i].calc_center_median() - Vector(head_middle))
                      for i in range(0, len(bm.faces), 50)])
    inward = bool(facing < 0)
    bmesh.ops.delete(bm, geom=[f for f in bm.faces if not picked[f.index]], context="FACES")
    # The sculpt's mesh is cut along its texture seams, so the ear falls apart into loose pieces until the
    # seams are welded.
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=EAR_WELD)
    bm.faces.index_update()
    # The ears are the pieces that lie well behind the eyes. The others are strips along the forehead.
    seen: set[int] = set()
    keep: set[int] = set()
    sides: dict[int, float] = {}
    for f in bm.faces:
        if f.index in seen:
            continue
        seen.add(f.index)
        stack, piece = [f], []
        while stack:
            g = stack.pop()
            piece.append(g)
            for e in g.edges:
                for h in e.link_faces:
                    if h.index not in seen:
                        seen.add(h.index)
                        stack.append(h)
        middle = np.mean([g.calc_center_median() for g in piece], axis=0)
        if middle[1] < eye_y - EAR_BEHIND:
            keep.update(g.index for g in piece)
            side = 1 if middle[0] > middle_x else -1
            sides[side] = sides.get(side, 0.0) + sum(g.calc_area() for g in piece)
    bmesh.ops.delete(bm, geom=[f for f in bm.faces if f.index not in keep], context="FACES")
    bmesh.ops.delete(bm, geom=[v for v in bm.verts if not v.link_faces], context="VERTS")
    if not bm.faces:
        bm.free()
        bpy.data.objects.remove(obj)
        info["ears"] = 0
        return None, info
    # kjk draws only the front of a face, so the ears must face away from the head.
    if inward:
        bmesh.ops.reverse_faces(bm, faces=bm.faces)
    bm.normal_update()
    for v in bm.verts:
        v.co -= v.normal * EAR_SINK
    bm.to_mesh(mesh)
    bm.free()
    mesh.update()
    count = triangle_count(obj)
    if count > 2 * EAR_TRIANGLES:
        mod = obj.modifiers.new("reduce", "DECIMATE")
        mod.decimate_type = "COLLAPSE"
        mod.ratio = 2 * EAR_TRIANGLES / count
        mod.use_collapse_triangulate = True
        with game_bake.edit([obj]):
            bpy.ops.object.modifier_apply(modifier=mod.name)
    for poly in obj.data.polygons:
        poly.use_smooth = True
    obj.data.materials.clear()
    co = world_vertices(obj)
    sunk = 0
    for i, p in enumerate(co):
        loc, normal, _, _ = skin_tree.find_nearest(Vector(p))
        if loc is None:
            continue
        d = (Vector(p) - loc).dot(normal)
        if d >= EAR_FLANGE or d <= -EAR_UNDER:
            continue
        target = -EAR_UNDER if d <= 0.0 else d - EAR_UNDER * (1.0 - d / EAR_FLANGE)
        co[i] = p + np.array(normal) * (target - d)
        sunk += 1
    inverse = np.array(obj.matrix_world.inverted())
    obj.data.vertices.foreach_set("co", (co @ inverse[:3, :3].T + inverse[:3, 3]).ravel())
    obj.data.update()
    info["root_points_sunk"] = sunk
    info["ears"] = len(sides)
    info["area_cm2"] = {str(k): round(v * 1e4, 2) for k, v in sorted(sides.items())}
    info["triangles_before"] = count
    info["triangles"] = triangle_count(obj)
    info["normals_faced_inward"] = inward
    info["each"] = []
    for side in sorted(sides):
        mine = co[(co[:, 0] - middle_x) * side > 0]
        lateral = (mine[:, 0] - middle_x) * side
        info["each"].append({"side": side, "box_mm": [(mine.min(0) * 1000).round(1).tolist(),
                                                      (mine.max(0) * 1000).round(1).tolist()],
                             "root_lateral_mm": round(float(np.percentile(lateral, 5)) * 1000, 1)})
    return obj, info


def clear_ears(cap: bpy.types.Object, edge_count: int, ears: dict, middle_x: float) -> int:
    """Move the cap's inner points near each ear toward the head's middle, so the cap lies inside the ear's root."""
    co = np.empty(len(cap.data.vertices) * 3)
    cap.data.vertices.foreach_get("co", co)
    co = co.reshape(-1, 3)
    moved = 0
    for ear in ears.get("each", []):
        side = ear["side"]
        lo = np.array(ear["box_mm"][0]) / 1000
        hi = np.array(ear["box_mm"][1]) / 1000
        limit = ear["root_lateral_mm"] / 1000 - EAR_CLEAR
        for i in range(edge_count, len(co)):
            p = co[i]
            dy = max(lo[1] - p[1], 0.0, p[1] - hi[1])
            dz = max(lo[2] - p[2], 0.0, p[2] - hi[2])
            w = 1.0 - math.hypot(dy, dz) / EAR_MARGIN
            lateral = (p[0] - middle_x) * side
            if w <= 0 or lateral <= limit:
                continue
            co[i, 0] = middle_x + side * (lateral - min(w, 1.0) * (lateral - limit))
            moved += 1
    cap.data.vertices.foreach_set("co", co.ravel())
    cap.data.update()
    return moved


def drop_lock(hair: bpy.types.Object, middle_x: float, eye_z: float) -> dict:
    """Delete the loose pieces of the sculpt's hair that make up the diagonal lock across the forehead."""
    mesh = hair.data
    m = np.array(hair.matrix_world)
    co = np.empty(len(mesh.vertices) * 3)
    mesh.vertices.foreach_get("co", co)
    co = co.reshape(-1, 3) @ m[:3, :3].T + m[:3, 3]
    edges = np.empty(len(mesh.edges) * 2, dtype=np.int64)
    mesh.edges.foreach_get("vertices", edges)
    a, b = edges.reshape(-1, 2).T
    label = np.arange(len(co))
    while True:
        low = np.minimum(label[a], label[b])
        new = label.copy()
        np.minimum.at(new, a, low)
        np.minimum.at(new, b, low)
        new = new[new]
        if (new == label).all():
            break
        label = new
    pieces, inverse = np.unique(label, return_inverse=True)
    lo = np.full((len(pieces), 3), np.inf)
    hi = np.full((len(pieces), 3), -np.inf)
    np.minimum.at(lo, inverse, co)
    np.maximum.at(hi, inverse, co)
    middle = (lo + hi) / 2
    (x1, z1), (x2, z2) = LOCK_LINE
    x = middle[:, 0] - middle_x
    line_z = z1 + (z2 - z1) * (x - x1) / (x2 - x1)
    doomed = ((np.abs(middle[:, 2] - eye_z - line_z) < LOCK_BAND) & (x > LOCK_X[0]) & (x < LOCK_X[1])
              & (lo[:, 2] - eye_z > LOCK_LOW) & (hi[:, 2] - eye_z < LOCK_HIGH))
    gone = doomed[inverse]
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bm.verts.ensure_lookup_table()
    bmesh.ops.delete(bm, geom=[bm.verts[i] for i in np.nonzero(gone)[0]], context="VERTS")
    bm.to_mesh(mesh)
    bm.free()
    mesh.update()
    return {"pieces": int(doomed.sum()), "vertices": int(gone.sum()), "of_pieces": len(pieces)}


def drop_bridges(shell: bpy.types.Object, hair_tree: BVHTree, middle_x: float, eye_y: float, eye_z: float) -> dict:
    """Delete the shell's faces that span a gap between two hanging locks in front of the ears."""
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(shell.data)
    m = shell.matrix_world
    doomed = []
    for f in bm.faces:
        c = m @ f.calc_center_median()
        if c.z - eye_z >= BRIDGE_TOP or c.y <= eye_y - TEMPLE_BEHIND or abs(c.x - middle_x) <= BRIDGE_SIDE:
            continue
        gap = hair_tree.find_nearest(c)[3]
        if gap is None or gap > BRIDGE_GAP:
            doomed.append(f)
    bmesh.ops.delete(bm, geom=doomed, context="FACES")
    bm.to_mesh(shell.data)
    bm.free()
    shell.data.update()
    return {"faces_deleted": len(doomed), "crumbs_after": drop_crumbs(shell, SMALLEST_PIECE)}


def front_skin(loc: Vector, normal: Vector, eye_y: float) -> bool:
    """True on the forehead, and on the temples in front of the ears."""
    if normal.y >= HUG_FACING:
        return True
    return normal.y >= TEMPLE_FACING and loc.y > eye_y - TEMPLE_BEHIND


def hug_forehead(shell: bpy.types.Object, skin_tree: BVHTree, middle_x: float, eye_y: float, eye_z: float) -> dict:
    """Lay the shell's points over the forehead and the temples down toward the skin."""
    co = world_vertices(shell)
    inverse = np.array(shell.matrix_world.inverted())

    def fade(distance_inside: float, over: float = HUG_FADE) -> float:
        return min(max(distance_inside / over, 0.0), 1.0)

    moved, before, after = 0, [], []
    for i, p in enumerate(co):
        above = p[2] - eye_z
        side = abs(p[0] - middle_x)
        w = fade(above - HUG_LOW) * fade(HUG_HIGH - above) * fade(HUG_SIDE - side)
        if w <= 0:
            continue
        loc, normal, _, _ = skin_tree.find_nearest(Vector(p))
        if loc is None or not front_skin(loc, normal, eye_y):
            continue
        off = float(np.dot(p - np.array(loc), np.array(normal)))
        if off <= HUG:
            continue
        w *= fade(HUG_NONE - off, HUG_NONE - HUG_FULL)
        if w <= 0:
            continue
        before.append(off)
        new_off = off - w * (1.0 - HUG_KEEP) * (off - HUG)
        co[i] = p - np.array(normal) * (off - new_off)
        after.append(new_off)
        moved += 1
    local = co @ inverse[:3, :3].T + inverse[:3, 3]
    shell.data.vertices.foreach_set("co", local.ravel())
    shell.data.update()
    return {"points_moved": moved,
            "off_skin_mm_before_50_90_max": (np.percentile(before, [50, 90, 100]) * 1000).round(1).tolist() if before else [],
            "off_skin_mm_after_50_90_max": (np.percentile(after, [50, 90, 100]) * 1000).round(1).tolist() if after else []}


def rest_temple_edges(shell: bpy.types.Object, skin_tree: BVHTree, middle_x: float, eye_y: float,
                      eye_z: float) -> dict:
    """Lay the shell's open edge on her right temple down into the skin, so that the lock ends without a wall."""
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(shell.data)
    m = shell.matrix_world
    inverse = m.inverted()

    def fade(distance_inside: float) -> float:
        return min(max(distance_inside / HUG_FADE, 0.0), 1.0)

    def goal(p: Vector):
        """The point TEMPLE_EDGE_SINK inside the skin under `p`, and the weight of the move, or None."""
        above = p.z - eye_z
        w = fade(above - HUG_LOW) * fade(SKIRT_HIGH - above) * fade(HUG_SIDE - abs(p.x - middle_x))
        if w <= 0.0 or (p.x - middle_x) * TEMPLE_EDGE_SIDE <= 0.0:
            return None
        loc, normal, _, dist = skin_tree.find_nearest(p)
        if loc is None or dist > TEMPLE_EDGE_MOST or abs(normal.x) < TEMPLE_EDGE_SIDEWAYS:
            return None
        if not front_skin(loc, normal, eye_y):
            return None
        if dist > 1e-6 and (p - loc).normalized().dot(normal) < TEMPLE_EDGE_OVER:
            return None
        return loc - normal * TEMPLE_EDGE_SINK, w

    edge_moves, inner_moves = {}, {}
    for v in bm.verts:
        if not v.is_boundary:
            continue
        p = m @ v.co
        found = goal(p)
        if found is None:
            continue
        target, w = found
        edge_moves[v] = (p + (target - p) * w, w)
    for v, (_, w) in edge_moves.items():
        for e in v.link_edges:
            u = e.other_vert(v)
            if u.is_boundary:
                continue
            p = m @ u.co
            found = goal(p)
            if found is None:
                continue
            target, wu = found
            share = TEMPLE_EDGE_INNER * min(w, wu)
            if u not in inner_moves or share > inner_moves[u][1]:
                inner_moves[u] = (p + (target - p) * share, share)
    lengths = []
    for moves in (edge_moves, inner_moves):
        for v, (q, _) in moves.items():
            lengths.append(((m @ v.co) - q).length)
            v.co = inverse @ q
    bm.to_mesh(shell.data)
    bm.free()
    shell.data.update()
    return {"edge_points": len(edge_moves), "inner_points": len(inner_moves),
            "moved_mm_50_90_max": (np.percentile(lengths, [50, 90, 100]) * 1000).round(1).tolist() if lengths else []}


def groove(shell: bpy.types.Object, skin_tree: BVHTree, middle_x: float, centre_y: float, rings: list,
           eye_z: float) -> dict:
    """Press the centre line at the back of the head toward the scalp, between the two tails."""
    if not rings:
        return {"points_moved": 0}
    co = world_vertices(shell)
    inverse = np.array(shell.matrix_world.inverted())
    low = max(float(c[2]) for c, _ in rings) + GROOVE_ABOVE
    high = eye_z + GROOVE_TOP
    moved, depths = 0, []
    for i, p in enumerate(co):
        side = abs(p[0] - middle_x)
        if side >= GROOVE_SIDE or p[1] >= centre_y or not (low < p[2] < high):
            continue
        w = (1.0 - side / GROOVE_SIDE) ** 2
        w *= min((p[2] - low) / HUG_FADE, 1.0) * min((high - p[2]) / HUG_FADE, 1.0)
        # The skin is open under the hair at the back, so the push runs level toward the head's upright middle
        # line instead of along the skin's normal. The cap is built later, inside the shell.
        inward = np.array([middle_x - p[0], centre_y - p[1], 0.0])
        inward /= max(float(np.linalg.norm(inward)), 1e-9)
        push = w * GROOVE_DEPTH
        if push <= 1e-5:
            continue
        co[i] = p + inward * push
        depths.append(push)
        moved += 1
    local = co @ inverse[:3, :3].T + inverse[:3, 3]
    shell.data.vertices.foreach_set("co", local.ravel())
    shell.data.update()
    return {"points_moved": moved, "from_mm_above_eyes": round((low - eye_z) * 1000, 1),
            "push_mm_50_max": (np.percentile(depths, [50, 100]) * 1000).round(1).tolist() if depths else []}


def nape_rise(side: np.ndarray) -> np.ndarray:
    """How far the nape's hairline is raised at each distance from the head's middle (m)."""
    side = np.minimum(np.abs(side), NAPE_SIDE)
    return NAPE_RISE * np.cos(0.5 * math.pi * side / NAPE_SIDE)


def nape_split(shell: bpy.types.Object, middle_x: float, centre_y: float) -> dict:
    """Cut the shell's large triangles at the nape into smaller ones, so its lower edge can bend into an arch.

    Returns the height of the shell's lowest point between the tails, where the arch starts.
    """
    import bmesh
    co = world_vertices(shell)
    side = co[:, 0] - middle_x
    middle = (np.abs(side) < NAPE_SIDE / 2) & (co[:, 1] < centre_y - 0.02)
    if not middle.any():
        return {"faces_added": 0}
    low = float(co[middle, 2].min())
    zone = (np.abs(side) < NAPE_SIDE + 0.006) & (co[:, 1] < centre_y) & (co[:, 2] < low + NAPE_BAND + 0.006)
    bm = bmesh.new()
    bm.from_mesh(shell.data)
    edges = [e for e in bm.edges if zone[e.verts[0].index] or zone[e.verts[1].index]]
    before = len(bm.faces)
    result = bmesh.ops.subdivide_edges(bm, edges=edges, cuts=NAPE_CUTS, use_grid_fill=True)
    touched = {f for g in result["geom"] if isinstance(g, bmesh.types.BMEdge) for f in g.link_faces}
    bmesh.ops.triangulate(bm, faces=[f for f in touched if len(f.verts) > 3])
    added = len(bm.faces) - before
    bm.to_mesh(shell.data)
    bm.free()
    shell.data.update()
    return {"faces_added": added, "edge_z": low}


def nape_lift(co: np.ndarray, movable: np.ndarray, skull: BVHTree, middle_x: float, centre_y: float,
              low: float, centre: Vector, rings: list) -> dict:
    """Raise the hair's lower edge between the two tails into an arch, so the neck shows as it does in the original.

    It runs after the bake, so the raised hair keeps the strands baked where it first lay. `co` is changed in place.
    """
    side = co[:, 0] - middle_x
    reach = NAPE_SIDE + NAPE_REACH
    zone = (movable & (np.abs(side) < reach) & (co[:, 1] < centre_y) & (co[:, 2] < low + NAPE_BAND)
            & (co[:, 2] > low - NAPE_DEEP))
    for ring_centre, axis in rings:
        d = co - np.asarray(ring_centre)
        down = d @ np.asarray(axis)
        off = np.linalg.norm(d - np.outer(down, axis), axis=1)
        zone &= ~((off < NAPE_RING_CLEAR) & (down > -NAPE_RING_CLEAR))
    # Each column's lowest point, and the lift that brings it onto the arch.
    edges = np.arange(-reach, reach + 1e-9, NAPE_COLUMN)
    middles = 0.5 * (edges[:-1] + edges[1:])
    column = np.clip(np.digitize(side, edges) - 1, 0, len(middles) - 1)
    bottom = np.full(len(middles), low)
    for k in range(len(middles)):
        here = zone & (column == k)
        if here.any():
            bottom[k] = co[here, 2].min()
    padded = np.pad(bottom, 1, mode="edge")
    bottom = np.minimum.reduce([padded[s:s + len(bottom)] for s in (0, 1, 2)])
    lift = np.maximum(low + nape_rise(middles) * (np.abs(middles) < NAPE_SIDE) - bottom, 0.0)
    lift = np.convolve(np.pad(lift, 1, mode="edge"), [0.25, 0.5, 0.25], mode="valid")
    point_bottom = np.interp(side, middles, bottom)
    point_lift = np.interp(side, middles, lift)
    beyond = np.maximum(lift - nape_rise(middles) * (np.abs(middles) < NAPE_SIDE), 0.0)
    moved, rises, pushed, level = 0, [], 0, 0
    for i in np.nonzero(zone)[0]:
        rise = float(point_lift[i]) * (1.0 - max(co[i, 2] - point_bottom[i], 0.0) / NAPE_BAND)
        raised = rise > 1e-5
        p = Vector(co[i]) + Vector((0.0, 0.0, max(rise, 0.0)))
        loc, normal, _, _ = skull.find_nearest(p)
        if loc is not None and (loc - centre).dot(normal) < 0.0:
            normal = -normal
        clear = NAPE_CLEAR if raised else NAPE_CLEAR_STILL
        if loc is not None and (p - loc).dot(normal) < clear:
            push = normal.copy()
            if push.z < 0.0:
                push.z = 0.0
                if push.length < NAPE_PUSH_LEAST:
                    push = Vector((p.x - centre.x, p.y - centre.y, 0.0))
                push.normalize()
                level += 1
            p += push * (clear - (p - loc).dot(normal))
            pushed += 1
        elif not raised:
            continue
        rises.append(p.z - co[i, 2])
        co[i] = p
        moved += 1
    return {"points_moved": moved, "pushed_off_the_head": pushed, "pushes_kept_level": level,
            "rise_mm_50_max": (np.percentile(rises, [50, 100]) * 1000).round(1).tolist() if rises else [],
            "column_bottom_mm_below_edge_max": round(float((low - bottom).max()) * 1000, 1),
            "extra_lift_mm_max": round(float(beyond.max()) * 1000, 1)}


def merge_tips(co: np.ndarray, movable: np.ndarray, rings: list) -> list:
    """Draw the short second point at the end of each tail into the main point's taper. `co` is changed in place."""
    reports = []
    for centre, axis in rings:
        c = np.array(centre, dtype=float)
        a = np.array(axis, dtype=float)
        a /= np.linalg.norm(a)
        rel = co - c
        along = rel @ a
        off = np.linalg.norm(rel - along[:, None] * a, axis=1)
        mine = movable & (along > 0.0) & (along < 0.2) & (off < 0.03)
        if not mine.any():
            continue
        tip = int(np.argmax(np.where(mine, along, -np.inf)))
        length = float(np.linalg.norm(co[tip] - c))
        line = (co[tip] - c) / length
        on_line = rel @ line
        t = on_line / length
        step = np.clip(((t - TIP_FROM) / (1.0 - TIP_FROM) * TIP_BINS).astype(int), 0, TIP_BINS - 1)
        # The tail's own middle line: the mean of the tip's points in each step, smoothed, ending at the main point.
        knot_t, knot_p = [], []
        for b in range(TIP_BINS):
            sel = mine & (t > TIP_FROM) & (step == b)
            if sel.sum() >= 3:
                knot_t.append(TIP_FROM + (b + 0.5) / TIP_BINS * (1.0 - TIP_FROM))
                knot_p.append(co[sel].mean(0))
        if len(knot_t) < 2:
            continue
        knots = np.array(knot_p)
        for _ in range(2):
            knots[1:-1] = 0.25 * knots[:-2] + 0.5 * knots[1:-1] + 0.25 * knots[2:]
        knot_t.append(1.0)
        knots = np.vstack([knots, co[tip]])
        mid = np.stack([np.interp(t, np.array(knot_t), knots[:, k]) for k in range(3)], 1)
        from_mid = co - mid
        radial = from_mid - (from_mid @ line)[:, None] * line
        r = np.linalg.norm(radial, axis=1)
        band = mine & (np.abs(t - TIP_FROM) < 0.05)
        if band.sum() < 3:
            continue
        r0 = float(np.percentile(r[band], TIP_SPREAD))
        # The outline in each sector, as the widest point in each step, kept from widening again further down.
        ref = np.cross(line, [0.0, 0.0, 1.0])
        if np.linalg.norm(ref) < 1e-6:
            ref = np.cross(line, [1.0, 0.0, 0.0])
        ref /= np.linalg.norm(ref)
        ref2 = np.cross(line, ref)
        angle = np.arctan2(radial @ ref2, radial @ ref)
        sector = ((angle + math.pi) / (2 * math.pi) * TIP_SECTORS).astype(int) % TIP_SECTORS
        tipzone = mine & (t > TIP_FROM)
        outline = np.full((TIP_SECTORS, TIP_BINS), -1.0)
        for i in np.nonzero(tipzone)[0]:
            outline[sector[i], step[i]] = max(outline[sector[i], step[i]], r[i])
        envelope = np.full((TIP_SECTORS, TIP_BINS), np.inf)
        for s in range(TIP_SECTORS):
            narrowest = np.inf
            for b in range(TIP_BINS):
                if outline[s, b] >= 0.0:
                    narrowest = min(narrowest, outline[s, b])
                envelope[s, b] = narrowest
        moved, shifts = 0, []
        for i in np.nonzero(tipzone)[0]:
            limit = r0 * (max(1.0 - t[i], 0.0) / (1.0 - TIP_FROM)) ** TIP_POWER
            limit = min(limit, float(envelope[sector[i], step[i]]))
            if r[i] > limit:
                new = co[i] - radial[i] * (1.0 - limit / r[i])
                shifts.append(float(np.linalg.norm(new - co[i])))
                co[i] = new
                moved += 1
        reports.append({"length_mm": round(length * 1000, 1), "start_radius_mm": round(r0 * 1000, 1),
                        "points_moved": moved,
                        "moved_mm_50_max": (np.percentile(shifts, [50, 100]) * 1000).round(1).tolist() if shifts else []})
    return reports


def nape_normals(skin: bpy.types.Object, hair: bpy.types.Object, cap_faces: list, middle_x: float,
                 centre_y: float) -> dict:
    """Give the neck's skin and the scalp cap the neck's own normal near their join under the nape's arch."""
    full = NAPE_SIDE + NAPE_REACH
    edge = opening_edge(skin)
    samples = []
    for a, b in zip(edge, np.roll(edge, -1, axis=0)):
        if not all(abs(p[0] - middle_x) < full + NAPE_REACH and p[1] < centre_y for p in (a, b)):
            continue
        steps = max(1, int(np.ceil(np.linalg.norm(b - a) / NAPE_NORMAL_STEP)))
        samples += [a + (b - a) * (k / steps) for k in range(steps)]
    if not samples:
        return {"edge_samples": 0}
    samples = np.array(samples)
    side_share = np.clip((full + NAPE_REACH - np.abs(samples[:, 0] - middle_x)) / NAPE_REACH, 0.0, 1.0)
    edge_tree = KDTree(len(samples))
    for i, q in enumerate(samples):
        edge_tree.insert(q, i)
    edge_tree.balance()

    # The neck's normal below each sample of the edge, from the skin's own normals in world space.
    skin_co = world_vertices(skin)
    rot = np.array(skin.matrix_world)[:3, :3]
    skin_n = np.empty(len(skin.data.vertices) * 3)
    skin.data.vertices.foreach_get("normal", skin_n)
    skin_n = skin_n.reshape(-1, 3) @ np.linalg.inv(rot)
    skin_n /= np.maximum(np.linalg.norm(skin_n, axis=1, keepdims=True), 1e-9)
    from_edge = np.array([edge_tree.find(q)[2] for q in skin_co])
    skin_points = KDTree(len(skin_co))
    for i, q in enumerate(skin_co):
        skin_points.insert(q, i)
    skin_points.balance()
    below = np.zeros_like(samples)
    for i, q in enumerate(samples):
        spot = q - np.array([0.0, 0.0, 2.0 * NAPE_NECK])
        near = [j for _, j, _ in skin_points.find_range(spot, NAPE_NORMAL_REACH) if from_edge[j] > NAPE_NORMAL_FADE]
        if near:
            below[i] = skin_n[near].mean(0)
    neck = np.zeros_like(samples)
    for i, q in enumerate(samples):
        near = [j for _, j, _ in edge_tree.find_range(q, NAPE_NORMAL_REACH)]
        total = below[near].sum(0)
        if np.linalg.norm(total) > 1e-6:
            neck[i] = total / np.linalg.norm(total)
    known = np.linalg.norm(neck, axis=1) > 0.5

    def give(obj: bpy.types.Object, faces) -> dict:
        mesh = obj.data
        rot = np.array(obj.matrix_world)[:3, :3]
        co = world_vertices(obj)
        count = len(mesh.loops)
        normals = np.empty(count * 3)
        mesh.corner_normals.foreach_get("vector", normals)
        normals = normals.reshape(-1, 3)
        vert_of = np.empty(count, dtype=np.int64)
        mesh.loops.foreach_get("vertex_index", vert_of)
        allowed = np.ones(count, dtype=bool)
        if faces is not None:
            starts = np.empty(len(mesh.polygons), dtype=np.int64)
            mesh.polygons.foreach_get("loop_start", starts)
            totals = np.empty(len(mesh.polygons), dtype=np.int64)
            mesh.polygons.foreach_get("loop_total", totals)
            allowed[:] = False
            allowed[starts[faces[0]]:starts[faces[1] - 1] + totals[faces[1] - 1]] = True
        # The neck's normal in the object's own space.
        local = neck @ rot
        local /= np.maximum(np.linalg.norm(local, axis=1, keepdims=True), 1e-9)
        share, target = {}, {}
        for v in np.unique(vert_of[allowed]):
            _, i, d = edge_tree.find(co[v])
            if d is None or d >= NAPE_NORMAL_FADE or not known[i]:
                continue
            t = min(1.0, (NAPE_NORMAL_FADE - d) / (NAPE_NORMAL_FADE - NAPE_NORMAL_FULL))
            w = t * t * (3.0 - 2.0 * t) * side_share[i]
            if w > 0.0:
                share[v], target[v] = w, local[i]
        turned = []
        for k in np.nonzero(allowed)[0]:
            v = vert_of[k]
            if v not in share:
                continue
            old = normals[k] / max(np.linalg.norm(normals[k]), 1e-9)
            angle = math.acos(min(1.0, max(-1.0, float(np.dot(old, target[v])))))
            if angle < 1e-4:
                continue
            if angle > math.radians(179.0):
                new = target[v].copy()
            else:
                # Along the arc from the old normal to the neck's normal.
                new = (math.sin((1.0 - share[v]) * angle) * old + math.sin(share[v] * angle) * target[v]) / math.sin(angle)
            new /= max(np.linalg.norm(new), 1e-9)
            turned.append(math.degrees(math.acos(min(1.0, max(-1.0, float(np.dot(new, old)))))))
            normals[k] = new
        mesh.normals_split_custom_set(normals.tolist())
        mesh.update()
        return {"points": len(share), "corners": len(turned),
                "turned_degrees_50_90_max": np.percentile(turned, [50, 90, 100]).round(1).tolist() if turned else []}

    return {"edge_samples": len(samples), "skin": give(skin, None), "cap": give(hair, cap_faces)}


def smooth_edges(obj: bpy.types.Object, more=None) -> dict:
    """Smooth the open edges of a mesh along their length, without shrinking them.

    Edge points where `more(p)` is true for their world place get further passes, with sharp tips held."""
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    neighbours: dict[bmesh.types.BMVert, list] = {}
    for e in bm.edges:
        if e.is_boundary:
            a, b = e.verts
            neighbours.setdefault(a, []).append(b)
            neighbours.setdefault(b, []).append(a)
    # Only points with exactly two neighbours on the edge lie on a simple edge line.
    chain = {v: n for v, n in neighbours.items() if len(n) == 2}
    start = {v: v.co.copy() for v in chain}
    for _ in range(EDGE_PASSES):
        for factor in (EDGE_SMOOTH, EDGE_UNSHRINK):
            new = {v: v.co + factor * ((n[0].co + n[1].co) / 2 - v.co) for v, n in chain.items()}
            for v, co in new.items():
                v.co = co
    extra = {v: n for v, n in chain.items() if more is not None and more(obj.matrix_world @ v.co)}
    held = set()
    for _ in range(EDGE_LOCK_PASSES if extra else 0):
        for factor in (EDGE_SMOOTH, EDGE_UNSHRINK):
            new = {}
            for v, n in extra.items():
                a, b = n[0].co - v.co, n[1].co - v.co
                if a.length > 0 and b.length > 0 and a.angle(b) < EDGE_TIP:
                    held.add(v)
                    continue
                new[v] = v.co + factor * ((n[0].co + n[1].co) / 2 - v.co)
            for v, co in new.items():
                v.co = co
    moved = [(v.co - start[v]).length for v in chain]
    bm.to_mesh(obj.data)
    bm.free()
    obj.data.update()
    return {"edge_points": len(chain), "lock_edge_points": len(extra), "lock_tips_held": len(held),
            "moved_mm_50_90_max": (np.percentile(moved, [50, 90, 100]) * 1000).round(2).tolist() if moved else []}


def smooth_lock_surface(obj: bpy.types.Object, middle_x: float, eye_z: float) -> dict:
    """Smooth the shell's inner points in the locks' area without shrinking it, with the open edges held."""
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    world = obj.matrix_world
    weight: dict[bmesh.types.BMVert, float] = {}
    for v in bm.verts:
        if v.is_boundary or not v.is_manifold or not v.link_edges:
            continue
        p = world @ v.co
        side = abs(p.x - middle_x)
        if not (p.z < eye_z + LOCK_TOP and side > LOCK_SIDE and p.y > LOCK_FRONT):
            continue
        weight[v] = min(1.0, (eye_z + LOCK_TOP - p.z) / LOCK_SURFACE_FADE, (side - LOCK_SIDE) / LOCK_SURFACE_FADE,
                        (p.y - LOCK_FRONT) / LOCK_SURFACE_FADE)
    start = {v: v.co.copy() for v in weight}
    around = {v: [e.other_vert(v) for e in v.link_edges] for v in weight}
    for _ in range(LOCK_SURFACE_PASSES):
        for factor in (EDGE_SMOOTH, EDGE_UNSHRINK):
            new = {}
            for v, w in weight.items():
                mean = Vector((0.0, 0.0, 0.0))
                for n in around[v]:
                    mean += n.co
                new[v] = v.co + w * factor * (mean / len(around[v]) - v.co)
            for v, co in new.items():
                v.co = co
    for v in weight:
        step = v.co - start[v]
        if step.length > LOCK_SURFACE_MOST:
            v.co = start[v] + step * (LOCK_SURFACE_MOST / step.length)
    moved = [(v.co - start[v]).length for v in weight]
    bm.to_mesh(obj.data)
    bm.free()
    obj.data.update()
    return {"points": len(weight),
            "moved_mm_50_90_max": (np.percentile(moved, [50, 90, 100]) * 1000).round(2).tolist() if moved else []}


def skirt(shell: bpy.types.Object, skin_tree: BVHTree, cap_tree: BVHTree, centre: Vector, middle_x: float,
          eye_y: float, eye_z: float) -> dict:
    """Close the gap between the shell's open edge and the forehead with a band of faces down to the skin.

    Where the scalp cap lies nearer than the skin, the skirt runs down onto the cap. On the cap the tests of where
    a point lies use the direction out from the head's middle `centre`, not the normal of the nearest face. The
    cap's faces near its front rim point up and back, and by their normal a shell edge in front of the rim tested
    as inside the head. On the skin the tests use the skin's normal. An edge with one end inside the head or
    touching it gets a triangle down to the other end's foot. The skirt's triangles are added at the end of the
    shell's faces, and the report gives their count."""
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(shell.data)
    m = shell.matrix_world
    inverse = m.inverted()
    feet: dict[int, bmesh.types.BMVert] = {}
    off: dict[int, float] = {}
    inside: set[int] = set()
    gaps = []
    tapered: list[bool] = []

    def foot(v):
        if v.index in feet:
            return feet[v.index]
        feet[v.index] = None
        off[v.index] = -1.0
        p = m @ v.co
        above = p.z - eye_z
        side = abs(p.x - middle_x)
        if not (HUG_LOW < above < SKIRT_HIGH and side < HUG_SIDE):
            return None
        reach = min(1.0, (above - HUG_LOW) / SKIRT_TAPER, (HUG_SIDE - side) / SKIRT_TAPER)
        loc, normal, _, dist = skin_tree.find_nearest(p)
        outward = normal
        c_loc, c_normal, _, c_dist = cap_tree.find_nearest(p)
        if c_loc is not None and (loc is None or c_dist < dist):
            loc, normal, dist = c_loc, c_normal, c_dist
            outward = (c_loc - centre).normalized()
        if loc is None:
            return None
        if not front_skin(loc, outward, eye_y):
            return None
        # The distance counts in full, not only along the outward direction. Near her temples the nearest skin
        # point lies on the edge of the skin's opening, and the shell's edge stands 6 to 7 mm beside it but only
        # 0.3 to 2.6 mm above it. Through that slot the hollow head and the room behind it showed.
        if (p - loc).dot(outward) < -SKIRT_TOUCH:
            inside.add(v.index)
            return None
        off[v.index] = dist
        if dist < SKIRT_TOUCH:
            return None
        if dist >= SKIRT_LEAST:
            gaps.append(dist)
        feet[v.index] = bm.verts.new(inverse @ (p + (loc - normal * SKIRT_SINK - p) * reach))
        tapered.append(reach < 1.0)
        return feet[v.index]

    def resting(v) -> bool:
        """True when a point has no foot because it lies inside the head or touches it."""
        return feet[v.index] is None and (v.index in inside or 0.0 <= off[v.index] < SKIRT_TOUCH)

    bm.verts.index_update()
    edges = [e for e in bm.edges if e.is_boundary]
    made = []
    corners = 0
    for e in edges:
        a, b = e.verts
        foot(a)
        foot(b)
        if max(off[a.index], off[b.index]) < SKIRT_LEAST:
            continue
        # The skirt continues the face on the other side of its edge, so its corners run the same way round.
        face = e.link_faces[0]
        loop = next(lp for lp in face.loops if lp.edge == e)
        first, second = (b, a) if loop.vert == a else (a, b)
        f1, f2 = feet[first.index], feet[second.index]
        # Where one end of the edge already touches the skin or lies inside the head, a triangle down to the other
        # end's foot closes the corner. Otherwise a small three-sided hole stays open there.
        if f1 is not None and f2 is not None:
            corner = None
        elif f2 is not None and resting(first):
            corner = (first, second, f2)
        elif f1 is not None and resting(second):
            corner = (first, second, f1)
        else:
            continue
        try:
            made.append(bm.faces.new(corner or (first, second, f2, f1)))
            corners += corner is not None
        except ValueError:
            continue
    for f in made:
        f.smooth = True
    triangles = sum(len(f.verts) - 2 for f in made)
    if made:
        bmesh.ops.triangulate(bm, faces=made)
    bm.to_mesh(shell.data)
    bm.free()
    shell.data.update()
    return {"pieces": len(made), "triangles": triangles, "corner_triangles": corners,
            "feet": len(tapered), "feet_tapered": int(sum(tapered)),
            "gap_mm_50_90_max": (np.percentile(gaps, [50, 90, 100]) * 1000).round(1).tolist() if gaps else []}


def nearest_fill(targets: np.ndarray, sources: np.ndarray, places, maps: list[np.ndarray], count: int = 1) -> int:
    """Give each target texel the values of the nearest source texel in 3D, in every map, and return the count.

    `targets` and `sources` are (size, size) masks. `places(rows, cols)` gives the 3D points of texels. With a
    `count` above 1, a target takes the mean of that many nearest sources instead, weighted by the inverse square
    of their distance, so that the filled texels blend into each other.
    """
    if not targets.any() or not sources.any():
        return 0
    rows, cols = np.nonzero(sources)
    step = max(1, len(rows) // NEAREST_SOURCES)
    rows, cols = rows[::step], cols[::step]
    tree = KDTree(len(rows))
    for i, q in enumerate(places(rows, cols)):
        tree.insert(q, i)
    tree.balance()
    t_rows, t_cols = np.nonzero(targets)
    count = min(count, len(rows))
    picks = np.zeros((len(t_rows), count), dtype=np.int64)
    weights = np.zeros((len(t_rows), count))
    for k, q in enumerate(places(t_rows, t_cols)):
        for j, (_, i, d) in enumerate(tree.find_n(q, count)):
            picks[k, j] = i
            weights[k, j] = 1.0 / max(d, 1e-5) ** 2
    weights /= np.maximum(weights.sum(1, keepdims=True), 1e-12)
    for m in maps:
        m[t_rows, t_cols, :3] = np.einsum("nk,nkc->nc", weights, m[rows[picks], cols[picks], :3])
        m[t_rows, t_cols, 3] = 1.0
    return len(t_rows)


def block_mean(a: np.ndarray, rows: int, cols: int) -> np.ndarray:
    """The means of `a` over a grid of rows by cols blocks."""
    r = np.linspace(0, a.shape[0], rows + 1).astype(int)
    c = np.linspace(0, a.shape[1], cols + 1).astype(int)
    sums = np.add.reduceat(np.add.reduceat(a, r[:-1], axis=0), c[:-1], axis=1)
    return sums / (np.diff(r)[:, None] * np.diff(c)[None, :])


def streaked_fill(colour: np.ndarray, normal: np.ndarray, targets: np.ndarray, sources: np.ndarray, places,
                  sheet: np.ndarray, coords, strength: np.ndarray | None = None) -> dict:
    """Give the target texels a smooth hair colour with streaks along the strands, and a flat normal.

    `sheet` is the strand sheet's colour, with its strips side by side and the strands running along the rows.
    `coords(points)` gives, for the texels' 3D points, the place across the strands in units of STREAK_WIDTH and
    the place along them as a share of 80% of STRIP_LENGTH. With `strength`, a (size, size) array, each target
    texel moves only that share of the way to the fill."""
    rows, cols = np.nonzero(targets)
    if not len(rows) or not sources.any():
        return {"texels": 0}
    base = colour.copy()
    nearest_fill(targets, sources, places, [base], UNDERSIDE_NEAREST)
    # The dense strips' strands over a darker gap, averaged into cells of about UNDERSIDE_CELL a side.
    # Only the middle 80% of each strip, in both directions, because its sides and ends are thinner.
    height, width = sheet.shape[:2]
    strip = width // STRIPS
    dense = np.concatenate([sheet[int(0.1 * height):int(0.9 * height),
                                  k * strip + int(0.1 * strip):k * strip + int(0.9 * strip)] for k in DENSE_STRIPS], 1)
    luma = dense[..., :3] @ LUMA
    alpha = dense[..., 3]
    strand_luma = float(np.median(luma[alpha > 0.5])) if (alpha > 0.5).any() else 1.0
    pattern = alpha * luma + (1.0 - alpha) * UNDERSIDE_GAP * strand_luma
    across_cells = max(1, round(STREAK_WIDTH / UNDERSIDE_CELL))
    along_cells = max(1, round(0.8 * STRIP_LENGTH / UNDERSIDE_CELL))
    cells = block_mean(pattern, along_cells, across_cells * len(DENSE_STRIPS))
    cells /= max(float(cells.mean()), 1e-6)
    across, along = coords(places(rows, cols))
    along = np.clip(along, 0.0, 1.0 - 1e-6)
    strip_of = np.floor(across).astype(int) % len(DENSE_STRIPS)
    col = strip_of * across_cells + ((across - np.floor(across)) * across_cells).astype(int)
    row = (along * along_cells).astype(int)
    shade = np.clip(cells[row, col], UNDERSIDE_RANGE[0], UNDERSIDE_RANGE[1])
    fill = np.clip(base[rows, cols, :3] * shade[:, None], 0.0, 1.0)
    share = np.ones((len(rows), 1)) if strength is None else strength[rows, cols][:, None]
    colour[rows, cols, :3] = colour[rows, cols, :3] * (1.0 - share) + fill * share
    colour[rows, cols, 3] = 1.0
    normal[rows, cols, :3] = normal[rows, cols, :3] * (1.0 - share) + np.array([0.5, 0.5, 1.0]) * share
    normal[rows, cols, 3] = 1.0
    return {"texels": int(len(rows)), "cells": [along_cells, across_cells * len(DENSE_STRIPS)],
            "shade_10_50_90": np.percentile(shade, [10, 50, 90]).round(2).tolist()}


def surface_blur(points: np.ndarray, values: np.ndarray, cell: float, r: int) -> np.ndarray:
    """Blur `values` (N, C) over the surface through `points` (N, 3), in metres, and return the blurred values.

    The values are summed into a 3D grid of `cell` metres, the grid is blurred by a box of `r` cells on each side,
    twice, and each point takes the grid's mean value at its own place, read between the 8 nearest cells."""
    margin = 2 * r + 2
    origin = points.min(0) - margin * cell
    shape = tuple(int(v) for v in np.ceil((points.max(0) - origin) / cell).astype(int) + margin + 1)
    cells = np.floor((points - origin) / cell).astype(int)
    width = values.shape[1] + 1
    grid = np.zeros((int(np.prod(shape)), width), dtype=np.float64)
    np.add.at(grid, np.ravel_multi_index(cells.T, shape),
              np.concatenate([values, np.ones((len(values), 1))], axis=1))
    grid = grid.reshape(shape + (width,))
    for _ in range(2):
        for axis in range(3):
            pad = [(0, 0)] * 4
            pad[axis] = (r + 1, r)
            c = np.cumsum(np.pad(grid, pad), axis=axis)
            length = c.shape[axis]
            grid = (np.take(c, np.arange(2 * r + 1, length), axis=axis)
                    - np.take(c, np.arange(0, length - 2 * r - 1), axis=axis))
    at = (points - origin) / cell - 0.5
    low = np.floor(at).astype(int)
    frac = at - low
    total = np.zeros((len(points), width))
    for dx in (0, 1):
        for dy in (0, 1):
            for dz in (0, 1):
                w = ((frac[:, 0] if dx else 1.0 - frac[:, 0]) * (frac[:, 1] if dy else 1.0 - frac[:, 1])
                     * (frac[:, 2] if dz else 1.0 - frac[:, 2]))
                total += w[:, None] * grid[low[:, 0] + dx, low[:, 1] + dy, low[:, 2] + dz]
    return total[:, :-1] / np.maximum(total[:, -1:], 1e-9)


def box_blur(a: np.ndarray, r: int) -> np.ndarray:
    c = np.cumsum(np.pad(a, ((r + 1, r), (0, 0)), mode="edge"), 0)
    a = (c[2 * r + 1:] - c[:-2 * r - 1]) / (2 * r + 1)
    c = np.cumsum(np.pad(a, ((0, 0), (r + 1, r)), mode="edge"), 1)
    return (c[:, 2 * r + 1:] - c[:, :-2 * r - 1]) / (2 * r + 1)


def colour_image(obj: bpy.types.Object) -> bpy.types.Image:
    for node in obj.active_material.node_tree.nodes:
        if node.type == "TEX_IMAGE" and node.image is not None:
            for link in node.outputs["Color"].links:
                if link.to_socket.name == "Base Color":
                    return node.image
    raise RuntimeError(f"{obj.name} has no colour texture.")


class Flow:
    """The strand direction over the sculpt's hair, read from its texture."""

    def __init__(self, hair: bpy.types.Object, rng: np.random.Generator):
        mesh = hair.data
        co = world_vertices(hair)
        tris, loops = loop_triangles(mesh)
        uv = np.empty(len(mesh.loops) * 2)
        mesh.uv_layers["UVMap"].data.foreach_get("uv", uv)
        uv = uv.reshape(-1, 2)
        p = co[tris]
        cross = np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0])
        area = np.linalg.norm(cross, axis=1) / 2
        normal = cross / np.maximum(2 * area[:, None], 1e-12)
        image = colour_image(hair)
        w, h = image.size
        pixels = np.empty(w * h * 4, dtype=np.float32)
        image.pixels.foreach_get(pixels)
        lum = pixels.reshape(h, w, 4)[..., :3] @ np.array([0.3, 0.59, 0.11], dtype=np.float32)
        del pixels
        g = box_blur(box_blur(lum, FLOW_BLUR[0]), FLOW_BLUR[0])
        gx = np.zeros_like(g)
        gy = np.zeros_like(g)
        gx[:, 1:-1] = (g[:, 2:] - g[:, :-2]) / 2
        gy[1:-1] = (g[2:] - g[:-2]) / 2
        r = FLOW_BLUR[1]
        jxx = box_blur(box_blur(gx * gx, r), r)
        jxy = box_blur(box_blur(gx * gy, r), r)
        jyy = box_blur(box_blur(gy * gy, r), r)
        pick = rng.choice(len(tris), FLOW_SAMPLES, p=area / area.sum())
        tuv = uv[loops[pick]]  # (N, 3, 2)
        centre_uv = tuv.mean(1)
        x = np.clip((centre_uv[:, 0] * w).astype(int), 0, w - 1)
        y = np.clip((centre_uv[:, 1] * h).astype(int), 0, h - 1)
        a, b, c = jxx[y, x], jxy[y, x], jyy[y, x]
        half = np.sqrt(((a - c) / 2) ** 2 + b ** 2)
        coherence = 2 * half / np.maximum(a + c, 1e-12)
        across = 0.5 * np.arctan2(2 * b, a - c)
        along_uv = np.stack([-np.sin(across), np.cos(across)], 1)
        du = np.stack([tuv[:, 1] - tuv[:, 0], tuv[:, 2] - tuv[:, 0]], 2)  # (N, 2, 2), columns are edges
        dp = np.stack([p[pick, 1] - p[pick, 0], p[pick, 2] - p[pick, 0]], 2)  # (N, 3, 2)
        det = du[:, 0, 0] * du[:, 1, 1] - du[:, 0, 1] * du[:, 1, 0]
        good = np.abs(det) > 1e-14
        inv = np.zeros_like(du)
        inv[good] = np.linalg.inv(du[good])
        d3 = np.einsum("nij,njk,nk->ni", dp, inv, along_uv)
        n = normal[pick]
        d3 -= np.einsum("ni,ni->n", d3, n)[:, None] * n
        length = np.linalg.norm(d3, axis=1)
        good &= length > 1e-9
        self.points = p[pick].mean(1)[good]
        self.normals = n[good]
        self.dirs = d3[good] / length[good, None]
        self.coherence = coherence[good]
        self.kd = KDTree(len(self.points))
        for i, q in enumerate(self.points):
            self.kd.insert(q, i)
        self.kd.balance()
        self.read = {"samples": int(good.sum()),
                     "coherence_10_50_90": np.percentile(self.coherence, [10, 50, 90]).round(2).tolist()}
        for _ in range(FLOW_ROUNDS):
            self.smooth()
        self.read["after_averaging_10_50_90"] = np.percentile(self.coherence, [10, 50, 90]).round(2).tolist()

    def smooth(self) -> None:
        dirs = np.zeros_like(self.dirs)
        agree = np.zeros(len(self.dirs))
        for i, q in enumerate(self.points):
            found = self.kd.find_range(q, FLOW_REACH)
            idx = np.fromiter((f[1] for f in found), dtype=np.int64)
            d = self.dirs[idx]
            sign = np.sign(d @ self.dirs[i])
            sign[sign == 0] = 1
            w = self.coherence[idx]
            total = (d * (sign * w)[:, None]).sum(0)
            dirs[i] = total
            agree[i] = np.linalg.norm(total) / max(w.sum(), 1e-9)
        n = self.normals
        dirs -= np.einsum("ni,ni->n", dirs, n)[:, None] * n
        self.dirs = dirs / np.maximum(np.linalg.norm(dirs, axis=1, keepdims=True), 1e-12)
        self.coherence = agree

    def at(self, p: Vector, along: Vector) -> Vector | None:
        total = Vector((0.0, 0.0, 0.0))
        weight = 0.0
        for _, i, dist in self.kd.find_n(p, FLOW_NEIGHBOURS):
            c = self.coherence[i]
            if c < FLOW_LEAST:
                continue
            d = Vector(self.dirs[i])
            w = c / (dist + 0.001)
            total += d * (w if d.dot(along) >= 0 else -w)
            weight += w
        if weight <= 0 or total.length < 1e-9:
            return None
        return total.normalized()


class Grid:
    """Points of the placed guide curves, for spacing the curves apart."""

    def __init__(self, cell: float):
        self.cell = cell
        self.cells: dict[tuple, list] = {}

    def key(self, p) -> tuple:
        return (int(math.floor(p[0] / self.cell)), int(math.floor(p[1] / self.cell)), int(math.floor(p[2] / self.cell)))

    def add(self, p: Vector) -> None:
        self.cells.setdefault(self.key(p), []).append(p.copy())

    def near(self, p: Vector, reach: float) -> bool:
        kx, ky, kz = self.key(p)
        span = int(math.ceil(reach / self.cell))
        for dx in range(-span, span + 1):
            for dy in range(-span, span + 1):
                for dz in range(-span, span + 1):
                    for q in self.cells.get((kx + dx, ky + dy, kz + dz), ()):
                        if (q - p).length < reach:
                            return True
        return False


def trace(tree: BVHTree, flow: Flow, grid: Grid, start: Vector, along: Vector, centre: Vector) -> list[Vector]:
    """Follow the strand direction from a point on the hair, one way, and return the points after the start."""
    points: list[Vector] = []
    p = start
    d = along
    length = 0.0
    while length < LONGEST / 2:
        loc, normal, _, _ = tree.find_nearest(p)
        if loc is None:
            break
        f = flow.at(loc, d)
        if f is None:
            break
        f = (f - normal * f.dot(normal))
        if f.length < 1e-9:
            break
        f.normalize()
        if f.dot(d) < math.cos(MOST_TURN):
            break
        nxt, nxt_normal, _, dist = tree.find_nearest(loc + normal * TRACK_LIFT + f * STEP)
        if nxt is None or dist > LEAVE:
            break
        # A jump across a gap to the next lock: the step's middle lies off the shell, or the shell turns sharply.
        if nxt_normal.dot(normal) < JUMP_NORMAL:
            break
        gap = tree.find_nearest((loc + nxt) / 2)[3]
        if gap is None or gap > GAP_MIDDLE:
            break
        advance = (nxt - loc).dot(f)
        if advance < 0.5 * STEP:
            break
        if grid.near(nxt, STOP_NEAR):
            break
        points.append(nxt)
        length += (nxt - loc).length
        p = nxt
        d = f
    return points


def guide_curves(tree: BVHTree, flow: Flow, centre: Vector, rng: np.random.Generator) -> list[list[Vector]]:
    grid = Grid(SEPARATION)
    curves = []
    order = rng.permutation(len(flow.points))
    for i in order:
        if flow.coherence[i] < FLOW_LEAST:
            continue
        q = Vector(flow.points[i])
        # Start on the outer side of the hair: the nearest surface seen from 4 mm outside.
        out = (q - centre).normalized()
        seed, normal, _, _ = tree.find_nearest(q + out * 0.004)
        if seed is None or grid.near(seed, SEPARATION):
            continue
        d = flow.at(seed, Vector(flow.dirs[i]))
        if d is None:
            continue
        ahead = trace(tree, flow, grid, seed, d, centre)
        behind = trace(tree, flow, grid, seed, -d, centre)
        curve = list(reversed(behind)) + [seed] + ahead
        length = sum((curve[k + 1] - curve[k]).length for k in range(len(curve) - 1))
        if length < SHORTEST:
            continue
        for p in curve:
            grid.add(p)
        curves.append(curve)
    return curves


def resample(curve: list[Vector], step: float) -> list[Vector]:
    pts = np.array([tuple(p) for p in curve])
    seg = np.linalg.norm(np.diff(pts, axis=0), axis=1)
    s = np.concatenate([[0.0], np.cumsum(seg)])
    count = max(2, int(round(s[-1] / step)) + 1)
    at = np.linspace(0.0, s[-1], count)
    out = np.stack([np.interp(at, s, pts[:, k]) for k in range(3)], 1)
    return [Vector(p) for p in out]


def smoothed(pts: list[Vector], tree: BVHTree) -> list[Vector]:
    """Smooth a resampled curve with its ends held, and lay it back onto the shell."""
    if len(pts) < 3:
        return pts
    for _ in range(CURVE_PASSES):
        pts = [pts[0]] + [(pts[k - 1] + 2 * pts[k] + pts[k + 1]) / 4 for k in range(1, len(pts) - 1)] + [pts[-1]]
    out = [pts[0]]
    for p in pts[1:-1]:
        loc = tree.find_nearest(p)[0]
        out.append(loc if loc is not None else p)
    return out + [pts[-1]]


def bent(pts: list[Vector]) -> bool:
    """True when a curve turns by more than CARD_BEND over two of its pieces."""
    turns = []
    for k in range(1, len(pts) - 1):
        a, b = pts[k] - pts[k - 1], pts[k + 1] - pts[k]
        if a.length < 1e-9 or b.length < 1e-9:
            turns.append(0.0)
            continue
        turns.append(a.angle(b))
    return any(turns[k] + turns[k + 1] > CARD_BEND for k in range(len(turns) - 1))


def tip_score(p: Vector) -> float:
    """Higher toward where her hair ends: lower down and further back."""
    return -p.z - 0.5 * p.y


class Sway:
    """Where her hair hangs free: the tails below the gold rings and the locks in front of the ears."""

    def __init__(self, gold: bpy.types.Object, skin_tree: BVHTree, eye_z: float):
        co = world_vertices(gold)
        self.skin_tree = skin_tree
        self.eye_z = eye_z
        m = np.array(gold.matrix_world)
        mesh = gold.data
        normals = np.empty(len(mesh.polygons) * 3)
        mesh.polygons.foreach_get("normal", normals)
        normals = normals.reshape(-1, 3) @ np.linalg.inv(m[:3, :3])
        normals /= np.maximum(np.linalg.norm(normals, axis=1), 1e-12)[:, None]
        middles = np.empty(len(mesh.polygons) * 3)
        mesh.polygons.foreach_get("center", middles)
        middles = middles.reshape(-1, 3) @ m[:3, :3].T + m[:3, 3]
        areas = np.empty(len(mesh.polygons))
        mesh.polygons.foreach_get("area", areas)
        # The two rings are the gold below the eyes, one on each side. A ring is a band about as tall as it is
        # wide, so the spread of its points does not show its axis. The axis is the direction that the band's
        # surface normals avoid: the least eigenvector of their area-weighted spread.
        self.rings = []
        self.ring_points = []
        for side in (-1, 1):
            ring = co[(co[:, 2] < eye_z) & (np.sign(co[:, 0]) == side)]
            if len(ring) < 10:
                continue
            self.ring_points.append(ring)
            centre = ring.mean(0)
            mine = (middles[:, 2] < eye_z) & (np.sign(middles[:, 0]) == side)
            n = normals[mine]
            _, vec = np.linalg.eigh((n * areas[mine][:, None]).T @ n)
            axis = vec[:, 0]
            if axis[2] > 0:
                axis = -axis
            self.rings.append((centre, axis))

    def tail_part(self, p: np.ndarray) -> float:
        """The freedom of a point below a gold ring, from 0 at the ring to 1 at TAIL_LENGTH below it."""
        free = 0.0
        for centre, axis in self.rings:
            d = p - centre
            down = float(d @ axis)
            off = float(np.linalg.norm(d - down * axis))
            if down > 0 and off < TAIL_REACH:
                free = max(free, min(1.0, down / TAIL_LENGTH))
        return free

    def lock_part(self, p: np.ndarray) -> tuple[float, bool] | None:
        """For a point in the area of the locks: its freedom by height, and whether it stands off the skin."""
        below = self.eye_z + LOCK_TOP - p[2]
        if below > 0 and p[1] > LOCK_FRONT and abs(p[0]) > LOCK_SIDE:
            loc, _, _, dist = self.skin_tree.find_nearest(Vector(p))
            return min(1.0, below / LOCK_LENGTH), loc is not None and dist > LOCK_OFF_SKIN
        return None

    def freedom(self, p: np.ndarray) -> float:
        free = self.tail_part(p)
        lock = self.lock_part(p)
        if lock is not None and lock[1]:
            free = max(free, lock[0])
        return free


def smooth_locks(co: np.ndarray, free: list[float], held: np.ndarray, sway: Sway) -> tuple[list[float], dict]:
    """Each point's freedom, with the locks' test of standing off the skin averaged over LOCK_SMOOTH."""
    parts = {}
    for i in range(len(co)):
        if not held[i]:
            part = sway.lock_part(co[i])
            if part is not None:
                parts[i] = part
    out = list(free)
    if not parts:
        return out, {"points": 0}
    order = list(parts)
    kd = KDTree(len(order))
    for k, i in enumerate(order):
        kd.insert(co[i], k)
    kd.balance()
    off = np.array([parts[i][1] for i in order], dtype=float)
    before = np.array([free[i] > SWAY_FREE for i in order])
    shares = []
    for i in order:
        share = float(off[[k for _, k, _ in kd.find_range(co[i], LOCK_SMOOTH)]].mean())
        shares.append(share)
        out[i] = max(sway.tail_part(co[i]), parts[i][0] * share)
    after = np.array([out[i] > SWAY_FREE for i in order])
    return out, {"points": len(order), "held_before": int((~before).sum()), "held_after": int((~after).sum()),
                 "share_10_50_90": np.percentile(shares, [10, 50, 90]).round(2).tolist()}


def weight_of(free: float) -> float:
    if free <= SWAY_FREE:
        return 0.0
    return SWAY_ROOT + (SWAY_TIP - SWAY_ROOT) * free


def triangle_count(obj: bpy.types.Object) -> int:
    return sum(len(poly.vertices) - 2 for poly in obj.data.polygons)


def drop_crumbs(obj: bpy.types.Object, smallest: float, where=None) -> int:
    """Delete the loose pieces of a mesh whose area is below `smallest` (m²), and return how many went. With
    `where`, only pieces whose middles (world, one row each) it marks True are deleted."""
    mesh = obj.data
    edges = np.empty(len(mesh.edges) * 2, dtype=np.int64)
    mesh.edges.foreach_get("vertices", edges)
    a, b = edges.reshape(-1, 2).T
    label = np.arange(len(mesh.vertices))
    while True:
        low = np.minimum(label[a], label[b])
        new = label.copy()
        np.minimum.at(new, a, low)
        np.minimum.at(new, b, low)
        new = new[new]
        if (new == label).all():
            break
        label = new
    area = np.empty(len(mesh.polygons))
    mesh.polygons.foreach_get("area", area)
    first = np.empty(len(mesh.polygons), dtype=np.int64)
    mesh.polygons.foreach_get("loop_start", first)
    loop_vert = np.empty(len(mesh.loops), dtype=np.int64)
    mesh.loops.foreach_get("vertex_index", loop_vert)
    piece = label[loop_vert[first]]
    total = np.bincount(piece, area, minlength=len(label))
    small = (total > 0) & (total < smallest)
    if where is not None and small.any():
        centre = np.empty(len(mesh.polygons) * 3)
        mesh.polygons.foreach_get("center", centre)
        centre = centre.reshape(-1, 3)
        m = np.array(obj.matrix_world)
        centre = centre @ m[:3, :3].T + m[:3, 3]
        middle = np.stack([np.bincount(piece, area * centre[:, k], minlength=len(label)) for k in range(3)], 1)
        middle /= np.maximum(total, 1e-12)[:, None]
        small &= where(middle)
    small = np.nonzero(small)[0]
    if len(small) == 0:
        return 0
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bm.faces.ensure_lookup_table()
    doomed = set(np.nonzero(np.isin(piece, small))[0].tolist())
    bmesh.ops.delete(bm, geom=[f for f in bm.faces if f.index in doomed], context="FACES")
    bm.to_mesh(mesh)
    bm.free()
    return len(small)


def fill_holes(obj: bpy.types.Object, longest_edge: float) -> dict:
    """Fill each hole of a mesh whose edge is shorter than `longest_edge` (m), with triangles."""
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    boundary = [e for e in bm.edges if e.is_boundary]
    seen: set[int] = set()
    holes, filled_edges = [], []
    for first in boundary:
        if first.index in seen:
            continue
        # Walk the boundary loop that holds this edge.
        loop, stack = [], [first]
        seen.add(first.index)
        while stack:
            e = stack.pop()
            loop.append(e)
            for v in e.verts:
                for f in v.link_edges:
                    if f.is_boundary and f.index not in seen:
                        seen.add(f.index)
                        stack.append(f)
        length = sum(e.calc_length() for e in loop)
        holes.append(length)
        if length < longest_edge:
            filled_edges.extend(loop)
    added = 0
    if filled_edges:
        made = bmesh.ops.holes_fill(bm, edges=filled_edges, sides=0)
        faces = made["faces"]
        added = len(faces)
        if faces:
            bmesh.ops.triangulate(bm, faces=faces)
    bm.to_mesh(obj.data)
    bm.free()
    obj.data.update()
    for poly in obj.data.polygons:
        poly.use_smooth = True
    short = sorted(length for length in holes if length < longest_edge)
    return {"open_edges": len(holes), "holes_filled": len(short), "faces_added": added,
            "filled_edge_mm": [round(length * 1000, 1) for length in short]}


def apply(obj: bpy.types.Object, kind: str, **settings) -> None:
    mod = obj.modifiers.new(kind.lower(), kind)
    for key, value in settings.items():
        setattr(mod, key, value)
    with game_bake.edit([obj]):
        bpy.ops.object.modifier_apply(modifier=mod.name)


def drop_inner_side(obj: bpy.types.Object, source_tree: BVHTree) -> dict:
    """Delete the faces of the shell's inner side, which face into the hair or toward the head."""
    mesh = obj.data
    own = tree_of(obj)
    n = len(mesh.polygons)
    centres = np.empty(n * 3)
    mesh.polygons.foreach_get("center", centres)
    normals = np.empty(n * 3)
    mesh.polygons.foreach_get("normal", normals)
    centres, normals = centres.reshape(-1, 3), normals.reshape(-1, 3)
    inner = np.zeros(n, dtype=bool)
    by_sculpt = 0
    for i in range(n):
        d = Vector(normals[i])
        _, sculpt_normal, _, _ = source_tree.find_nearest(Vector(centres[i]))
        if sculpt_normal is not None and sculpt_normal.dot(d) < 0:
            inner[i] = True
            by_sculpt += 1
            continue
        start = Vector(centres[i]) + d * RAY_START
        hit, hit_normal, _, _ = own.ray_cast(start, d, INNER_REACH)
        if hit is not None and hit_normal.dot(d) > 0:
            inner[i] = True
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(mesh)
    bm.faces.ensure_lookup_table()
    bmesh.ops.delete(bm, geom=[bm.faces[i] for i in np.nonzero(inner)[0]], context="FACES")
    bm.to_mesh(mesh)
    bm.free()
    mesh.update()
    return {"faces_before": n, "inner_faces_deleted": int(inner.sum()), "of_them_against_the_sculpt": by_sculpt}


def opening_edge(skin: bpy.types.Object) -> np.ndarray:
    """The skin's opening under the hair, in world space: the open edge loop that reaches highest, in order."""
    return world_vertices(skin)[opening_loop(skin)]


def opening_loop(skin: bpy.types.Object) -> list[int]:
    """The vertex numbers of the skin's opening under the hair: the open edge loop that reaches highest, in order."""
    import bmesh
    bm = bmesh.new()
    bm.from_mesh(skin.data)
    world = np.array(skin.matrix_world)
    co = np.array([v.co for v in bm.verts]) @ world[:3, :3].T + world[:3, 3]
    nexts: dict[int, list[int]] = {}
    for e in bm.edges:
        if e.is_boundary:
            a, b = e.verts[0].index, e.verts[1].index
            nexts.setdefault(a, []).append(b)
            nexts.setdefault(b, []).append(a)
    bm.free()
    loops, seen = [], set()
    for first in nexts:
        if first in seen:
            continue
        loop, prev, cur = [first], None, first
        seen.add(first)
        while True:
            step = [n for n in nexts[cur] if n != prev and (n not in seen or (n == first and len(loop) > 2))]
            if not step or step[0] == first:
                break
            prev, cur = cur, step[0]
            loop.append(cur)
            seen.add(cur)
        loops.append(loop)
    return max(loops, key=lambda lp: co[lp, 2].max())


def flatten_nape_ledge(skin: bpy.types.Object, skin_tree: BVHTree, middle_x: float, centre_y: float,
                       eye_z: float) -> dict:
    """Move the neck's skin just below the opening's edge at the back onto the line of the neck below it."""
    co = world_vertices(skin)
    edge = co[opening_loop(skin)]
    reach = NAPE_SIDE + NAPE_REACH
    back = edge[(edge[:, 1] < centre_y) & (np.abs(edge[:, 0] - middle_x) < reach + 0.01) & (edge[:, 2] < eye_z)]
    if len(back) < 2:
        return {"points_moved": 0}
    back = back[np.argsort(back[:, 0])]
    moves = []
    for i, p in enumerate(co):
        s = abs(p[0] - middle_x)
        if s >= reach or p[1] >= centre_y:
            continue
        rim_y = float(np.interp(p[0], back[:, 0], back[:, 1]))
        rim_z = float(np.interp(p[0], back[:, 0], back[:, 2]))
        if not (rim_z - NAPE_NECK < p[2] <= rim_z + 1e-4) or p[1] > rim_y + NAPE_LEDGE_FRONT:
            continue
        lines = [skin_tree.ray_cast(Vector((p[0], rim_y - 0.03, rim_z - k * NAPE_NECK)), Vector((0.0, 1.0, 0.0)), 0.06)[0]
                 for k in (1, 2)]
        if lines[0] is None or lines[1] is None:
            continue
        slope = (lines[0].y - lines[1].y) / NAPE_NECK
        line_y = lines[0].y + slope * (p[2] - lines[0].z)
        w = 1.0 if s <= NAPE_SIDE else 1.0 - (s - NAPE_SIDE) / NAPE_REACH
        move = w * max(line_y - p[1], 0.0)
        if move > 1e-5:
            co[i, 1] += move
            moves.append(move)
    inverse = np.array(skin.matrix_world.inverted())
    local = co @ inverse[:3, :3].T + inverse[:3, 3]
    skin.data.vertices.foreach_set("co", local.ravel())
    skin.data.update()
    sizes = np.array(moves) * 1000 if moves else np.zeros(1)
    return {"points_moved": len(moves), "moved_mm_50_max": np.percentile(sizes, [50, 100]).round(1).tolist()}


def scalp_cap(edge: np.ndarray, head_middle: np.ndarray, face_tree: BVHTree,
              shell_tree: BVHTree) -> tuple[bpy.types.Object, dict]:
    """A cap over the skin's opening that follows the skull.

    The cap is a height field over the plane of the opening's edge. Its rings shrink from the edge toward the
    middle of the edge's outline in that plane. Each ring point rises along the edge's mean normal from the
    plain blend of the edge's heights until it meets the sculpt's face part, which holds the skull under the
    hair, if that is near. The heights are then evened out, with the edge fixed, and kept under the shell."""
    count = len(edge)
    # The edge's mean normal (Newell's method), facing away from the head's middle.
    nxt = np.roll(edge, -1, 0)
    up = np.array([((edge[:, 1] - nxt[:, 1]) * (edge[:, 2] + nxt[:, 2])).sum(),
                   ((edge[:, 2] - nxt[:, 2]) * (edge[:, 0] + nxt[:, 0])).sum(),
                   ((edge[:, 0] - nxt[:, 0]) * (edge[:, 1] + nxt[:, 1])).sum()])
    up /= np.linalg.norm(up)
    mean = edge.mean(0)
    if up @ (mean - head_middle) < 0:
        up = -up
    side = np.cross(up, [0.0, 0.0, 1.0] if abs(up[2]) < 0.9 else [1.0, 0.0, 0.0])
    side /= np.linalg.norm(side)
    other = np.cross(up, side)
    flat = np.stack([(edge - mean) @ side, (edge - mean) @ other], 1)
    height = (edge - mean) @ up
    # The outline's middle in the plane (its area centroid).
    a, b = flat, np.roll(flat, -1, 0)
    cross = a[:, 0] * b[:, 1] - b[:, 0] * a[:, 1]
    area = cross.sum() / 2
    middle = ((a + b) * cross[:, None]).sum(0) / (6 * area)
    pick = np.round(np.linspace(0, count, CAP_POINTS, endpoint=False)).astype(int)
    # Where along `up` the skull lies over a point of the plane, if the face part is there.
    hits = 0

    def skull(q: np.ndarray, guess: float) -> float:
        nonlocal hits
        base = mean + side * q[0] + other * q[1]
        start = base + up * (guess - 0.08)
        hit = face_tree.ray_cast(Vector(start), Vector(up), 0.16)
        if hit[0] is not None:
            h = float((np.array(hit[0]) - mean) @ up)
            if abs(h - guess) < CAP_TRUST * 0.1:
                hits += 1
                return h
        return guess

    centre_h = skull(middle, float(height.max()) + 0.01)
    rings_q = np.zeros((CAP_RINGS, CAP_POINTS, 2))
    rings_h = np.zeros((CAP_RINGS, CAP_POINTS))
    rings_q[0], rings_h[0] = flat[pick], height[pick]
    for j in range(1, CAP_RINGS):
        t = j / CAP_RINGS
        for m, k in enumerate(pick):
            q = (1 - t) * flat[k] + t * middle
            # The plain guess rises like a dome from the edge to the middle.
            guess = (1 - t) * height[k] + t * centre_h + 0.25 * math.sin(math.pi * t) * (centre_h - height[k])
            rings_q[j, m], rings_h[j, m] = q, skull(q, guess)
    for _ in range(CAP_SMOOTH):
        inner = rings_h[1:].copy()
        around = (np.roll(inner, 1, 1) + np.roll(inner, -1, 1)) / 2
        below = rings_h[:-1]
        above = np.vstack([rings_h[2:], np.full((1, CAP_POINTS), centre_h)])
        rings_h[1:] = 0.4 * inner + 0.3 * around + 0.15 * below + 0.15 * above
    lowered = 0

    def placed(q: np.ndarray, h: float) -> tuple:
        nonlocal lowered
        p = mean + side * q[0] + other * q[1] + up * h
        hit = shell_tree.ray_cast(Vector(p - up * 0.03), Vector(up), 0.03 + CAP_UNDER)
        if hit[0] is not None:
            lowered += 1
            p = np.array(hit[0]) - up * CAP_UNDER
        return tuple(p)

    verts = [tuple(p) for p in edge]
    ring_index = [list(range(count))]
    for j in range(1, CAP_RINGS):
        ids = []
        for m in range(CAP_POINTS):
            ids.append(len(verts))
            verts.append(placed(rings_q[j, m], rings_h[j, m]))
        ring_index.append(ids)
    tip = len(verts)
    verts.append(placed(middle, float(rings_h[-1].mean() * 0.5 + centre_h * 0.5)))
    faces = []
    first = ring_index[1]
    for m in range(CAP_POINTS):
        a0, b0 = pick[m], pick[(m + 1) % CAP_POINTS]
        span = [(a0 + i) % count for i in range((b0 - a0) % count + 1)]
        p, q = first[m], first[(m + 1) % CAP_POINTS]
        half = len(span) // 2
        for i in range(len(span) - 1):
            faces.append((span[i], span[i + 1], p if i < half else q))
        faces.append((span[half], q, p))
    for j in range(1, CAP_RINGS - 1):
        lo, hi = ring_index[j], ring_index[j + 1]
        for m in range(CAP_POINTS):
            n = (m + 1) % CAP_POINTS
            faces.append((lo[m], lo[n], hi[n], hi[m]))
    last = ring_index[-1]
    for m in range(CAP_POINTS):
        faces.append((last[m], last[(m + 1) % CAP_POINTS], tip))
    mesh = bpy.data.meshes.new("hair-cap")
    mesh.from_pydata(verts, [], faces)
    mesh.validate()
    normals = np.empty(len(mesh.polygons) * 3)
    mesh.polygons.foreach_get("normal", normals)
    outward = float(((normals.reshape(-1, 3) @ up) > 0).mean())
    if outward < 0.5:
        mesh.flip_normals()
        outward = 1 - outward
    obj = bpy.data.objects.new("hair-cap", mesh)
    bpy.context.scene.collection.objects.link(obj)
    co = np.array(verts)
    info = {"edge_points": count, "triangles": sum(len(f) - 2 for f in faces), "skull_hits": hits,
            "points_kept_inside_the_shell": lowered, "facing_up": round(outward, 3),
            "normal": up.round(3).tolist(), "rise_mm": round(float(centre_h - height.mean()) * 1000, 1),
            "box_mm": [(co.min(0) * 1000).round(1).tolist(), (co.max(0) * 1000).round(1).tolist()]}
    return obj, info


def lift_cap_front(cap: bpy.types.Object, shell_tree: BVHTree, eye_y: float) -> dict:
    """Lift the cap's inner points at the front of the head up toward the shell, so no trough stays under the roll."""
    import bmesh

    def weight(y: float) -> float:
        return min(max((y - (eye_y - CAP_FRONT[1])) / (CAP_FRONT[1] - CAP_FRONT[0]), 0.0), 1.0)

    co = world_vertices(cap)
    bm = bmesh.new()
    bm.from_mesh(cap.data)
    before = len(bm.faces)
    edges = [e for e in bm.edges if not e.is_boundary and min(weight(co[v.index][1]) for v in e.verts) > 0]
    if edges and CAP_FRONT_CUTS:
        result = bmesh.ops.subdivide_edges(bm, edges=edges, cuts=CAP_FRONT_CUTS, use_grid_fill=True)
        touched = {f for g in result["geom"] if isinstance(g, bmesh.types.BMEdge) for f in g.link_faces}
        bmesh.ops.triangulate(bm, faces=[f for f in touched if len(f.verts) > 3])
    added = len(bm.faces) - before
    bm.verts.index_update()
    rim = np.array([v.is_boundary for v in bm.verts], dtype=bool)
    bm.to_mesh(cap.data)
    bm.free()
    cap.data.update()
    co = world_vertices(cap)
    inverse = np.array(cap.matrix_world.inverted())
    rises = []
    for i in range(len(co)):
        if rim[i]:
            continue
        p = co[i]
        w = weight(p[1])
        if w <= 0:
            continue
        want = w * CAP_LIFT
        hit = shell_tree.ray_cast(Vector(p), Vector((0.0, 0.0, 1.0)), want + CAP_UNDER)
        rise = want if hit[0] is None else hit[3] - CAP_UNDER
        if rise <= 0:
            continue
        co[i] = p + np.array([0.0, 0.0, rise])
        rises.append(rise)
    local = co @ inverse[:3, :3].T + inverse[:3, 3]
    cap.data.vertices.foreach_set("co", local.ravel())
    cap.data.update()
    return {"faces_added": added, "points_lifted": len(rises),
            "lift_mm_50_max": (np.percentile(rises, [50, 100]) * 1000).round(1).tolist() if rises else []}


def nape_cap(cap: bpy.types.Object, edge: np.ndarray, skin_tree: BVHTree, middle_x: float, centre_y: float,
             low: float) -> dict:
    """Bend the cap under the nape's arch so that it continues the neck upward."""
    import bmesh
    reach = NAPE_SIDE + NAPE_REACH
    co = world_vertices(cap)
    side = co[:, 0] - middle_x
    zone = ((np.abs(side) < reach + 0.004) & (co[:, 1] < centre_y)
            & (co[:, 2] < low + NAPE_RISE + NAPE_MARGIN + NAPE_CAP_FADE + 0.004))
    bm = bmesh.new()
    bm.from_mesh(cap.data)
    edges = [e for e in bm.edges if zone[e.verts[0].index] or zone[e.verts[1].index]]
    before = len(bm.faces)
    if edges:
        result = bmesh.ops.subdivide_edges(bm, edges=edges, cuts=NAPE_CUTS, use_grid_fill=True)
        touched = {f for g in result["geom"] if isinstance(g, bmesh.types.BMEdge) for f in g.link_faces}
        bmesh.ops.triangulate(bm, faces=[f for f in touched if len(f.verts) > 3])
    added = len(bm.faces) - before
    bm.to_mesh(cap.data)
    bm.free()
    cap.data.update()
    # The opening's edge across the back of the head, as heights and depths along x.
    co = world_vertices(cap)
    back = edge[(edge[:, 1] < centre_y) & (np.abs(edge[:, 0] - middle_x) < reach + 0.01)]
    if len(back) < 2:
        return {"faces_added": added, "points_moved": 0}
    back = back[np.argsort(back[:, 0])]
    moves = []
    for i, p in enumerate(co):
        s = p[0] - middle_x
        if abs(s) >= reach or p[1] >= centre_y:
            continue
        rim_y = float(np.interp(p[0], back[:, 0], back[:, 1]))
        rim_z = float(np.interp(p[0], back[:, 0], back[:, 2]))
        if p[2] <= rim_z + 1e-4:
            continue
        top = low + float(nape_rise(np.array([s]))[0]) * (abs(s) < NAPE_SIDE) + NAPE_MARGIN
        w = min(max(1.0 - (p[2] - max(top, rim_z)) / NAPE_CAP_FADE, 0.0), 1.0)
        if w <= 0.0:
            continue
        hit = skin_tree.ray_cast(Vector((p[0], rim_y - 0.03, rim_z - NAPE_NECK)), Vector((0.0, 1.0, 0.0)), 0.06)
        if hit[0] is None:
            continue
        slope = min(max((rim_y - hit[0].y) / NAPE_NECK, -0.5), 0.5)
        move = w * (rim_y + slope * (p[2] - rim_z) - p[1])
        co[i, 1] += move
        moves.append(move)
    inverse = np.array(cap.matrix_world.inverted())
    local = co @ inverse[:3, :3].T + inverse[:3, 3]
    cap.data.vertices.foreach_set("co", local.ravel())
    cap.data.update()
    sizes = np.abs(moves) * 1000 if moves else np.zeros(1)
    return {"faces_added": added, "points_moved": len(moves),
            "moved_mm_50_max": np.percentile(sizes, [50, 100]).round(1).tolist(),
            "moved_back_share": round(float(np.mean(np.array(moves) < 0)) if moves else 0.0, 2)}


def remeshed(source: bpy.types.Object, name: str, thicken: float, voxel: float, triangles: int,
             outer_only: bool = False, report: dict | None = None) -> bpy.types.Object:
    """A smooth, reduced copy of a sculpt part, in world space, with only its outer side if `outer_only`."""
    mesh = source.data.copy()
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.scene.collection.objects.link(obj)
    obj.matrix_world = source.matrix_world.copy()
    with game_bake.edit([obj]):
        bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
    if thicken > 0:
        mod = obj.modifiers.new("thicken", "SOLIDIFY")
        mod.thickness = thicken
        mod.offset = 0.0
        with game_bake.edit([obj]):
            bpy.ops.object.modifier_apply(modifier=mod.name)
    if voxel > 0:
        apply(obj, "REMESH", mode="VOXEL", voxel_size=voxel, use_smooth_shade=True)
        apply(obj, "SMOOTH", factor=0.5, iterations=SHELL_SMOOTH)
        apply(obj, "SHRINKWRAP", target=source, wrap_method="NEAREST_SURFACEPOINT", wrap_mode="OUTSIDE_SURFACE",
              offset=SHELL_OFFSET)
        drop_crumbs(obj, SMALLEST_PIECE)
    if outer_only:
        inner = drop_inner_side(obj, tree_of(source))
        inner["crumbs_after"] = drop_crumbs(obj, SMALLEST_PIECE)
        if report is not None:
            report["shell_inner_side"] = inner
        print(f"[head_hair] shell inner side {json.dumps(inner)}", flush=True)
    # The reduction can stop short of its ratio, so it runs again until the count is near the target.
    for _ in range(4):
        count = triangle_count(obj)
        if count <= triangles * 1.05:
            break
        mod = obj.modifiers.new("reduce", "DECIMATE")
        mod.decimate_type = "COLLAPSE"
        mod.ratio = triangles / count
        mod.use_collapse_triangulate = True
        with game_bake.edit([obj]):
            bpy.ops.object.modifier_apply(modifier=mod.name)
    if outer_only:
        holes = fill_holes(obj, HOLE_EDGE)
        if report is not None:
            report["shell_holes"] = holes
        print(f"[head_hair] shell holes {json.dumps(holes)}", flush=True)
    for poly in obj.data.polygons:
        poly.use_smooth = True
    obj.data.materials.clear()
    return obj


def build_cards(curves: list[list[Vector]], tree: BVHTree, sway: Sway, centre: Vector, rng: np.random.Generator,
                in_front=None, clasp: KDTree | None = None, edge: KDTree | None = None, in_locks=None,
                over_fine_points=None):
    """The cards' vertices (world), their faces, texture coordinates per face corner and sway freedom. A card
    that does not hang is left out when `in_front` marks FRONT_SHARE of its points."""
    verts, faces, uvs, free, joins = [], [], [], [], []
    hanging_cards = 0
    narrowed = 0
    dropped = 0
    dropped_fine = 0
    dropped_short = 0
    dropped_bent = 0
    dropped_clasp = 0
    dropped_thread = 0
    dropped_edge = 0
    trimmed = 0
    trimmed_away = 0
    for curve in curves:
        if tip_score(curve[0]) > tip_score(curve[-1]):
            curve = list(reversed(curve))
        pts = resample(curve, CARD_SEGMENT)
        if bent(pts):
            dropped_bent += 1
            continue
        pts = smoothed(pts, tree)
        count = len(pts)
        s = np.concatenate([[0.0], np.cumsum([(pts[k + 1] - pts[k]).length for k in range(count - 1)])])
        freedoms = [sway.freedom(np.array(p)) for p in pts]
        hangs = max(freedoms) > SWAY_FREE
        if not hangs and in_front is not None and np.mean([in_front(p) for p in pts]) >= FRONT_SHARE:
            dropped += 1
            continue
        if hangs:
            strip = int(rng.choice(CLUMP_STRIPS))
            tip_width = HANGING_TIP_WIDTH
        elif rng.random() < WISP_SHARE:
            strip = int(rng.choice(WISP_STRIPS))
            tip_width = TIP_WIDTH
        else:
            strip = int(rng.choice(DENSE_STRIPS))
            tip_width = TIP_WIDTH
        width = rng.uniform(*CARD_WIDTH)
        u0 = (strip + STRIP_MARGIN) / STRIPS
        u1 = (strip + 1 - STRIP_MARGIN) / STRIPS
        if not hangs and clasp is not None and any(clasp.find(p)[2] < CLASP_CLEAR for p in pts):
            dropped_clasp += 1
            continue
        if (edge is not None and in_locks is not None and np.mean([in_locks(p) for p in pts]) >= 0.5
                and float(np.median([edge.find(p)[2] for p in pts])) < CARD_EDGE_CLEAR):
            dropped_edge += 1
            continue
        if over_fine_points is not None and np.mean([over_fine_points(p) for p in pts]) >= 0.5:
            dropped_fine += 1
            continue
        def lay(pts: list) -> tuple:
            """The card's vertices, texture coordinates and freedoms along `pts`, and which points are squeezed."""
            nonlocal narrowed
            count = len(pts)
            s = np.concatenate([[0.0], np.cumsum([(pts[k + 1] - pts[k]).length for k in range(count - 1)])])
            length = s[-1]
            card_verts, card_uvs, card_free, squeezed = [], [], [], []
            for k, p in enumerate(pts):
                t = pts[min(k + 1, count - 1)] - pts[max(k - 1, 0)]
                t.normalize()
                loc, normal, _, _ = tree.find_nearest(p)
                # The shell is closed and its normals all point out of the hair.
                normal = normal if loc is not None else (p - centre).normalized()
                side = normal.cross(t).normalized()
                share = s[k] / length
                half = width / 2 * (1 - (1 - tip_width) * share)
                half *= ROOT_WIDTH + (1 - ROOT_WIDTH) * min(s[k] / ROOT_LENGTH, 1.0)
                lifts = HANGING_LIFT if hangs else CARD_LIFT
                lift = lifts[0] + (lifts[1] - lifts[0]) * share
                base = p + normal * lift
                while half > CARD_LEAST_HALF:
                    reach = max(tree.find_nearest(base + side * sign * half)[3] or 0.0 for sign in (-1.0, 1.0))
                    if reach <= lift + CARD_OVERHANG:
                        break
                    half = max(CARD_LEAST_HALF, half * CARD_NARROW)
                    narrowed += 1
                squeezed.append(half <= CARD_LEAST_HALF * 1.001)
                card_verts += [base - side * half, base + side * half]
                v = 0.5 * (length - s[k]) / max(length, STRIP_LENGTH)
                card_uvs.append(((u0, v), (u1, v)))
                card_free += [freedoms[k], freedoms[k]]
            return card_verts, card_uvs, card_free, squeezed

        card_verts, card_uvs, card_free, squeezed = lay(pts)
        thin = sum(squeezed)
        locked = in_locks is not None and np.mean([in_locks(p) for p in pts]) >= 0.5
        if locked:
            # The root is narrow on purpose, so only points past the root's narrowing count.
            near_edge = [edge is not None and edge.find(p)[2] < CARD_EDGE_CLEAR for p in pts]
            cut = next((k for k in range(1, count) if (squeezed[k] or near_edge[k]) and s[k] >= ROOT_LENGTH), None)
            if cut is not None:
                if cut < CARD_KEEP:
                    trimmed_away += 1
                    continue
                pts = pts[:cut]
                count = len(pts)
                freedoms = freedoms[:cut]
                hangs = max(freedoms) > SWAY_FREE
                card_verts, card_uvs, card_free, squeezed = lay(pts)
                thin = sum(squeezed)
                trimmed += 1
        if locked and count < LOCK_CARD_POINTS:
            dropped_short += 1
            continue
        # A card squeezed to its narrowest at many points does not fit its lock and shows as a loose thread.
        if thin >= THREAD_SHARE * count:
            dropped_thread += 1
            continue
        hanging_cards += int(hangs)
        first = len(verts)
        verts += card_verts
        uvs += card_uvs
        free += card_free
        for k in range(count - 1):
            a = first + 2 * k
            faces.append((a, a + 2, a + 3, a + 1))
        if hangs:
            joins.append(first + 2 * next(k for k, f in enumerate(freedoms) if f > SWAY_FREE))
    corner_uv = []
    lookup = {}
    for idx, pair in enumerate(uvs):
        lookup[2 * idx] = pair[0]
        lookup[2 * idx + 1] = pair[1]
    for face in faces:
        corner_uv.append([lookup[v] for v in face])
    print(f"[head_hair] card points narrowed {narrowed} times", flush=True)
    return verts, faces, corner_uv, free, joins, hanging_cards, {"front": dropped, "bent": dropped_bent,
                                                                 "over_the_clasp": dropped_clasp,
                                                                 "threads": dropped_thread,
                                                                 "at_lock_edges": dropped_edge,
                                                                 "lock_cards_ended_early": trimmed,
                                                                 "lock_cards_too_short": trimmed_away,
                                                                 "lock_cards_with_few_points": dropped_short,
                                                                 "over_the_fine_points": dropped_fine}


def uv_corners(mesh: bpy.types.Mesh) -> np.ndarray:
    """The texture coordinates of every face corner. Read them again after each trip through edit mode,
    because Blender rebuilds the layer there and an older reference points at freed memory."""
    co = np.empty(len(mesh.loops) * 2)
    mesh.uv_layers.active.data.foreach_get("uv", co)
    return co.reshape(-1, 2)


def set_uv_corners(mesh: bpy.types.Mesh, co: np.ndarray) -> None:
    mesh.uv_layers.active.data.foreach_set("uv", np.ascontiguousarray(co, dtype=np.float64).ravel())


def _clip_area(a: np.ndarray, b: np.ndarray) -> float:
    """The area that two counter-clockwise triangles in the plane share."""
    poly = [tuple(p) for p in a]
    for i in range(3):
        e0, e1 = b[i], b[(i + 1) % 3]
        def side(q):
            return (e1[0] - e0[0]) * (q[1] - e0[1]) - (e1[1] - e0[1]) * (q[0] - e0[0])
        out = []
        for j in range(len(poly)):
            p0, p1 = poly[j], poly[(j + 1) % len(poly)]
            s0, s1 = side(p0), side(p1)
            if s0 >= 0.0:
                out.append(p0)
            if (s0 >= 0.0) != (s1 >= 0.0):
                t = s0 / (s0 - s1)
                out.append((p0[0] + t * (p1[0] - p0[0]), p0[1] + t * (p1[1] - p0[1])))
        poly = out
        if not poly:
            return 0.0
    return 0.5 * abs(sum(poly[k][0] * poly[k - 1][1] - poly[k - 1][0] * poly[k][1] for k in range(len(poly))))


def split_overlaps(obj: bpy.types.Object, faces: slice) -> dict:
    """Move one face of each pair of faces in `faces` whose texture areas overlap into its own island.

    Faces that share a point of the mesh are neighbours and never count as a pair. The faces to move are chosen so
    that no two faces of one pair both move, and the moved faces are shifted together by a small step, so that the
    moved faces that touch each other stay one island."""
    mesh = obj.data
    co = uv_corners(mesh)
    polys = mesh.polygons
    first, stop, _ = faces.indices(len(polys))
    tris, owner = [], []
    for f in range(first, stop):
        loops = list(polys[f].loop_indices)
        for k in range(1, len(loops) - 1):
            t = co[[loops[0], loops[k], loops[k + 1]]]
            area = (t[1, 0] - t[0, 0]) * (t[2, 1] - t[0, 1]) - (t[2, 0] - t[0, 0]) * (t[1, 1] - t[0, 1])
            if abs(area) < 1e-14:
                continue
            tris.append(t if area > 0 else t[::-1])
            owner.append(f)
    if not tris:
        return {"pairs": 0, "faces_moved": 0}
    tris = np.array(tris)
    areas = np.abs(np.cross(tris[:, 1] - tris[:, 0], tris[:, 2] - tris[:, 0])) / 2.0
    low, high = tris.min(1), tris.max(1)
    cell = float(np.median(high - low)) * 2.0
    grid: dict[tuple[int, int], list[int]] = {}
    for i in range(len(tris)):
        for gx in range(int(low[i, 0] // cell), int(high[i, 0] // cell) + 1):
            for gy in range(int(low[i, 1] // cell), int(high[i, 1] // cell) + 1):
                grid.setdefault((gx, gy), []).append(i)
    points = {f: set(polys[f].vertices) for f in set(owner)}
    pairs = set()
    for members in grid.values():
        for a_i in range(len(members)):
            a = members[a_i]
            for b in members[a_i + 1:]:
                fa, fb = owner[a], owner[b]
                if fa == fb or (min(fa, fb), max(fa, fb)) in pairs or points[fa] & points[fb]:
                    continue
                if (low[a] > high[b]).any() or (low[b] > high[a]).any():
                    continue
                if _clip_area(tris[a], tris[b]) > EAR_OVERLAP_SHARE * min(areas[a], areas[b]):
                    pairs.add((min(fa, fb), max(fa, fb)))
    # Two-colour the faces of the pairs, and move one colour.
    links: dict[int, list[int]] = {}
    for fa, fb in pairs:
        links.setdefault(fa, []).append(fb)
        links.setdefault(fb, []).append(fa)
    colour: dict[int, int] = {}
    for start in sorted(links):
        if start in colour:
            continue
        colour[start] = 0
        queue = [start]
        while queue:
            f = queue.pop()
            for g in links[f]:
                if g not in colour:
                    colour[g] = 1 - colour[f]
                    queue.append(g)
    moved = sorted(f for f, c in colour.items() if c == 1)
    if moved:
        loops = np.concatenate([np.arange(polys[f].loop_start, polys[f].loop_start + polys[f].loop_total)
                                for f in moved])
        centre = co[loops].mean(0)
        step = np.where(centre < 0.5, 1.0, -1.0) * 0.002
        co[loops] += step
        set_uv_corners(mesh, co)
    return {"pairs": len(pairs), "faces_moved": len(moved),
            "pairs_left_after_colouring": sum(colour[a] == colour[b] for a, b in pairs)}


def pack_top_half(obj: bpy.types.Object, small_faces: slice | None = None, own_faces: slice | None = None) -> dict:
    """Unwrap the shell, the cap and the gold and pack them into the top half of the sheet, without turning
    islands. The faces in `small_faces` get CAP_TEXELS of their share. The faces in `own_faces` (the ears) are
    packed on their own into a corner of their own."""
    import bmesh
    # With the selection shared between the mesh and its texture coordinates, every selected face takes part.
    bpy.context.scene.tool_settings.use_uv_select_sync = True
    with game_bake.edit([obj]):
        bpy.ops.object.mode_set(mode="EDIT")
        bpy.ops.mesh.select_all(action="SELECT")
        bpy.ops.uv.smart_project(angle_limit=math.radians(66), island_margin=0.0, area_weight=0.0,
                                 correct_aspect=True, scale_to_bounds=False)
        bpy.ops.object.mode_set(mode="OBJECT")
    overlaps = split_overlaps(obj, own_faces) if own_faces is not None else None
    co = uv_corners(obj.data)
    if small_faces is not None:
        starts = np.empty(len(obj.data.polygons), dtype=np.int64)
        obj.data.polygons.foreach_get("loop_start", starts)
        counts = np.empty(len(obj.data.polygons), dtype=np.int64)
        obj.data.polygons.foreach_get("loop_total", counts)
        loops = np.concatenate([np.arange(a, a + c) for a, c in zip(starts[small_faces], counts[small_faces])])
        anchor = co[loops].mean(0)
        co[loops] = anchor + (co[loops] - anchor) * math.sqrt(CAP_TEXELS)
    # The top half of the sheet is twice as wide as it is tall. Islands half as wide pack into a square
    # that then stretches back to the right shape. Halving the width, not doubling the height, keeps
    # every island in the first tile, so that the packing does not spill into a second one.
    co[:, 0] *= 0.5
    set_uv_corners(obj.data, co)
    own = np.zeros(len(obj.data.polygons), dtype=bool)
    if own_faces is not None:
        own[own_faces] = True
    starts = np.empty(len(obj.data.polygons), dtype=np.int64)
    obj.data.polygons.foreach_get("loop_start", starts)
    counts = np.empty(len(obj.data.polygons), dtype=np.int64)
    obj.data.polygons.foreach_get("loop_total", counts)
    own_loop = np.repeat(own, counts)
    report = {}
    groups = [("hair", ~own, (0.0, 0.0), (1.0 - (EAR_SHARE + EAR_GAP if own.any() else 0.0), 1.0))]
    if own.any():
        # A square in the packing space, whose width was halved, is twice as wide as tall on the sheet's top half.
        groups.append(("ears", own, (1.0 - EAR_SHARE, 0.0), (EAR_SHARE, EAR_SHARE)))
    for name, faces, (u0, v0), (du, dv) in groups:
        with game_bake.edit([obj]):
            bpy.ops.object.mode_set(mode="EDIT")
            bpy.ops.mesh.select_mode(type="FACE")
            bm = bmesh.from_edit_mesh(obj.data)
            for f in bm.faces:
                f.select_set(bool(faces[f.index]))
            bm.select_flush_mode()
            bmesh.update_edit_mesh(obj.data)
            bpy.ops.uv.pack_islands(udim_source="CLOSEST_UDIM", rotate=False, margin=PACK_MARGIN,
                                    shape_method="CONCAVE")
            bpy.ops.object.mode_set(mode="OBJECT")
        co = uv_corners(obj.data)
        mine = own_loop if name == "ears" else ~own_loop
        part = co[mine]
        # The packing must end inside the square. Anything outside would repeat into the strand half of the sheet.
        low, high = part.min(0), part.max(0)
        outside = int(((part < 0) | (part > 1)).any(1).sum())
        scale = 1.0 / max(float((high - np.minimum(low, 0.0)).max()), 1.0)
        part = (part - np.minimum(low, 0.0)) * scale
        part[:, 0] = u0 + part[:, 0] * du
        part[:, 1] = v0 + part[:, 1] * dv
        co[mine] = part
        set_uv_corners(obj.data, co)
        report[name] = {"corners_outside_after_packing": outside,
                        "box_after_packing": [low.round(4).tolist(), high.round(4).tolist()], "shrunk_to_fit": round(scale, 4)}
    co = uv_corners(obj.data)
    co[:, 1] = 0.5 + co[:, 1] * 0.5
    set_uv_corners(obj.data, co)
    if overlaps is not None:
        report["ear_overlaps"] = overlaps
    return report


def read_png(path: Path, width: int, height: int, colour: bool) -> np.ndarray:
    image = bpy.data.images.load(str(path))
    image.colorspace_settings.name = "sRGB" if colour else "Non-Color"
    if tuple(image.size) != (width, height):
        image.scale(width, height)
    pixels = np.empty(width * height * 4, dtype=np.float32)
    image.pixels.foreach_get(pixels)
    bpy.data.images.remove(image)
    return pixels.reshape(height, width, 4)


def fallback_strands(width: int, height: int, rng: np.random.Generator) -> dict[str, np.ndarray]:
    """Plain vertical strands, for a run before hair_strands.py has made its sheet."""
    colour = np.zeros((height, width, 4), dtype=np.float32)
    normal = np.zeros_like(colour)
    rm = np.zeros_like(colour)
    x = np.arange(width)
    strip = width // STRIPS
    alpha = np.zeros((height, width), dtype=np.float32)
    for k in range(width // 3):
        cx = rng.uniform(0, width)
        start = rng.uniform(0.0, 0.2) * height
        alpha[int(start):, :] = np.maximum(alpha[int(start):, :], np.exp(-((x - cx) / 1.2) ** 2)[None, :])
    edge = np.minimum(x % strip, strip - 1 - x % strip) / (strip * 0.15)
    alpha *= np.clip(edge, 0, 1)[None, :]
    colour[..., :3] = (0.30, 0.17, 0.09)
    colour[..., 3] = alpha
    normal[..., :3] = (0.5, 0.5, 1.0)
    normal[..., 3] = 1
    rm[..., 0] = 0.45
    rm[..., 2] = 1
    rm[..., 3] = 1
    return {"colour": colour, "normal": normal, "rm": rm}


def with_backs(co: np.ndarray, faces: list, corner_uv: list, free: list, picked: list[int]):
    """Add a back face for each picked face, on copies of its vertices just behind the originals."""
    # Each vertex's normal over the picked faces, which the copy moves against.
    normal = np.zeros_like(co)
    for f in picked:
        corner = co[list(faces[f])]
        n = np.cross(corner[1] - corner[0], corner[2] - corner[0])
        for v in faces[f]:
            normal[v] += n
    copy: dict[int, int] = {}
    co_list = [co]
    extra_co = []
    for f in picked:
        for v in faces[f]:
            if v not in copy:
                copy[v] = len(co) + len(extra_co)
                length = np.linalg.norm(normal[v])
                extra_co.append(co[v] - (normal[v] / length * BACK_OFFSET if length > 0 else 0.0))
                free.append(free[v])
    for f in picked:
        faces.append(tuple(copy[v] for v in reversed(faces[f])))
        corner_uv.append(list(reversed(corner_uv[f])))
    if extra_co:
        co_list.append(np.array(extra_co))
    return np.concatenate(co_list), len(copy)


def preview_material(name: str, colour: Path, normal: Path, cutout: bool) -> bpy.types.Material:
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nodes, links = mat.node_tree.nodes, mat.node_tree.links
    bsdf = nodes["Principled BSDF"]
    tex = nodes.new("ShaderNodeTexImage")
    tex.image = bpy.data.images.load(str(colour))
    links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    ntex = nodes.new("ShaderNodeTexImage")
    ntex.image = bpy.data.images.load(str(normal))
    ntex.image.colorspace_settings.name = "Non-Color"
    nmap = nodes.new("ShaderNodeNormalMap")
    links.new(ntex.outputs["Color"], nmap.inputs["Color"])
    links.new(nmap.outputs["Normal"], bsdf.inputs["Normal"])
    bsdf.inputs["Roughness"].default_value = 0.5
    if cutout:
        cut = nodes.new("ShaderNodeMath")
        cut.operation = "GREATER_THAN"
        cut.inputs[1].default_value = 0.35
        links.new(tex.outputs["Alpha"], cut.inputs[0])
        links.new(cut.outputs["Value"], bsdf.inputs["Alpha"])
    # kjk culls back faces, so the preview shows nothing there either.
    output = next(n for n in nodes if n.type == "OUTPUT_MATERIAL")
    geometry = nodes.new("ShaderNodeNewGeometry")
    clear = nodes.new("ShaderNodeBsdfTransparent")
    mix = nodes.new("ShaderNodeMixShader")
    links.new(geometry.outputs["Backfacing"], mix.inputs["Fac"])
    links.new(bsdf.outputs["BSDF"], mix.inputs[1])
    links.new(clear.outputs["BSDF"], mix.inputs[2])
    links.new(mix.outputs["Shader"], output.inputs["Surface"])
    return mat


def render_views(out: Path, name: str, centre: Vector, objects: list[bpy.types.Object]) -> list[str]:
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 48
    # Cards and back faces stack many transparent layers; the default limit would end rays early.
    scene.render.resolution_x = 900
    scene.cycles.transparent_max_bounces = 64
    scene.render.resolution_y = 1100
    scene.render.film_transparent = False
    world = scene.world or bpy.data.worlds.new("world")
    scene.world = world
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.35, 0.35, 0.37, 1)
    world.node_tree.nodes["Background"].inputs["Strength"].default_value = 0.6
    cam = bpy.data.objects.new("hair-camera", bpy.data.cameras.new("hair-camera"))
    scene.collection.objects.link(cam)
    scene.camera = cam
    cam.data.type = "ORTHO"
    key = bpy.data.objects.new("hair-key", bpy.data.lights.new("hair-key", "SUN"))
    scene.collection.objects.link(key)
    key.data.energy = 2.5
    shown = set(objects)
    for obj in scene.objects:
        if obj.type == "MESH":
            obj.hide_render = obj not in shown
    files = []
    views = (("front", 0, 0.30, 0.0), ("left", 90, 0.30, 0.0), ("back", 180, 0.30, 0.0), ("right", 270, 0.30, 0.0),
             ("three-quarter", 35, 0.17, 0.015))
    for label, angle, scale, lift in views:
        a = math.radians(angle)
        # Angle 0 looks at her face from the front (+Y); 90 looks at her left side (-X).
        d = Vector((-math.sin(a), math.cos(a), 0.0))
        cam.data.ortho_scale = scale
        target = centre + Vector((0.0, 0.0, lift))
        cam.location = target + d * 0.8
        cam.rotation_euler = (-d).to_track_quat("-Z", "Y").to_euler()
        key.rotation_euler = (-(d + Vector((0.3, 0.0, 0.6)))).to_track_quat("-Z", "Y").to_euler()
        path = out / f"{name}-hair-{label}.png"
        scene.render.filepath = str(path)
        bpy.ops.render.render(write_still=True)
        files.append(str(path))
    bpy.data.objects.remove(cam, do_unlink=True)
    bpy.data.objects.remove(key, do_unlink=True)
    return files


def inside_cuffs(co: np.ndarray, movable: np.ndarray, sway: Sway, cards: np.ndarray | None = None) -> list[dict]:
    """Fit the tails to their gold rings, in place. Within a ring's height the shell's surface lies just inside the
    bands' outer side, so the bands sit flush on the cuff. Above and below, the hair is only kept inside. The points
    in `cards` lie under the ring's inner side within its height and do not widen out within CUFF_CARD_HOLD of it."""
    out = []
    for (centre, axis), ring in zip(sway.rings, sway.ring_points):
        q = ring - centre
        along = q @ axis
        gold_r = np.linalg.norm(q - np.outer(along, axis), axis=1)
        inner = float(np.percentile(gold_r, CUFF_INNER))
        top, bottom = float(along.min()), float(along.max())
        # Two directions across the axis, for the angle around it.
        u = np.cross(axis, [0.0, 0.0, 1.0] if abs(axis[2]) < 0.9 else [1.0, 0.0, 0.0])
        u /= np.linalg.norm(u)
        w = np.cross(axis, u)
        sector_of = ((np.arctan2(q @ w, q @ u) % (2 * np.pi)) / (2 * np.pi) * CUFF_SECTORS).astype(int) % CUFF_SECTORS
        # The inner side height by height and sector by sector, so that each narrow band sits on the hair all the
        # way around as well as the wide one.
        edges = np.arange(top, bottom + CUFF_SLICE, CUFF_SLICE)
        middles, radii, table = [], [], []
        for lo, hi in zip(edges[:-1], edges[1:]):
            here = (along >= lo) & (along < hi)
            if here.sum() >= CUFF_SLICE_POINTS:
                middles.append((lo + hi) / 2)
                slice_r = float(np.percentile(gold_r[here], CUFF_INNER))
                slice_out = float(np.percentile(gold_r[here], CUFF_OUTER))
                radii.append(slice_r)
                row = []
                for k in range(CUFF_SECTORS):
                    cell = here & (sector_of == k)
                    outer_k = (float(np.percentile(gold_r[cell], CUFF_OUTER)) if cell.sum() >= CUFF_SECTOR_POINTS
                               else slice_out)
                    # The hair reaches to just inside the band's outer side, but never in past its inner side. The
                    # inner side is taken CUFF_INSIDE further in below, so the outer side is moved out by as much.
                    row.append(max(outer_k - CUFF_FLUSH + CUFF_INSIDE, slice_r))
                table.append(row)
        if not middles:
            middles, radii, table = [(top + bottom) / 2], [inner], [[inner] * CUFF_SECTORS]
        table = np.array(table)
        d = co - centre
        a = d @ axis
        radial = d - np.outer(a, axis)
        r = np.linalg.norm(radial, axis=1)
        past = np.maximum(top - a, 0.0) + np.maximum(a - bottom, 0.0)
        card = np.zeros(len(co), dtype=bool) if cards is None else cards
        past = np.where(card, np.maximum(past - CUFF_CARD_HOLD, 0.0), past)
        # The inner side at each point's height, in each sector, then between the two nearest sectors' middles.
        by_sector = np.stack([np.interp(a, middles, table[:, k]) for k in range(CUFF_SECTORS)], axis=1)
        place = (np.arctan2(d @ w, d @ u) % (2 * np.pi)) / (2 * np.pi) * CUFF_SECTORS - 0.5
        k0 = np.floor(place).astype(int)
        f = place - k0
        rows_ = np.arange(len(co))
        inner_here = (1 - f) * by_sector[rows_, k0 % CUFF_SECTORS] + f * by_sector[rows_, (k0 + 1) % CUFF_SECTORS]
        # A card lies under the ring's inner side, slice by slice, and is never pushed out toward the bands.
        inner_here = np.where(card, np.interp(a, middles, radii), inner_here)
        allowed = inner_here - CUFF_INSIDE + CUFF_FLARE * past
        inside = (a > top) & (a < bottom)
        # Within the ring, the tail's surface lies on the inner side. Above and below, it is only kept inside.
        pick = (movable & (a > top - CUFF_BELOW) & (a < bottom + CUFF_BELOW) & (r < inner + CUFF_REACH)
                & (r > 1e-6) & ((r > allowed) | (inside & ~card & (r > allowed - CUFF_SNAP))))
        moved = np.abs(r[pick] - allowed[pick])
        co[pick] = centre + np.outer(a[pick], axis) + radial[pick] / r[pick][:, None] * allowed[pick][:, None]
        # The nearest gold at the same height sets the last limit.
        kd = KDTree(len(ring))
        for k, g in enumerate(ring):
            kd.insert(g, k)
        kd.balance()
        local = 0
        for i in np.nonzero(movable & inside & (r < inner + CUFF_REACH))[0]:
            d_i = co[i] - centre
            a_i = float(d_i @ axis)
            rad_i = d_i - a_i * axis
            r_i = float(np.linalg.norm(rad_i))
            near = [k for _, k, _ in kd.find_n(co[i], CUFF_NEAREST) if abs(along[k] - a_i) < CUFF_LEVEL]
            if not near or r_i < 1e-6:
                continue
            limit = float(gold_r[near].max()) - CUFF_FLUSH
            if r_i > limit:
                co[i] = centre + a_i * axis + rad_i / r_i * limit
                local += 1
        out.append({"inner_radius_mm_least_most": [round(min(radii) * 1000, 1), round(max(radii) * 1000, 1)],
                    "height_mm": round((bottom - top) * 1000, 1), "points_moved": int(pick.sum()),
                    "card_points_moved": int((pick & card).sum()),
                    "moved_mm_50_max": (np.percentile(moved, [50, 100]) * 1000).round(1).tolist() if len(moved) else [],
                    "held_under_nearest_gold": local})
    return out


def soft_hairline(skin: bpy.types.Object, cover: BVHTree, texture_in: Path, texture_out: Path, eye_y: float,
                  eye_z: float, bare=None, expose=None, nape=None, middle_x: float = 0.0) -> dict:
    """Even the painted brown band of skin just outside the hair's edge into the nearby skin's tone.

    The opening's edge counts as the hair's edge, except where `bare` says that no hair reaches down to it. Where
    `nape(points)` is true, dark spots take the tone of the neck.
    """
    t0 = time.time()
    image = bpy.data.images.load(str(texture_in))
    image.colorspace_settings.name = "sRGB"
    big = image.size[0]
    pixels = np.empty(big * big * 4, dtype=np.float32)
    image.pixels.foreach_get(pixels)
    bpy.data.images.remove(image)
    full = pixels.reshape(big, big, 4)
    grid = HAIRLINE_GRID
    step = big // grid
    small = full[..., :3].reshape(grid, step, grid, step, 3).mean(axis=(1, 3))
    co = world_vertices(skin)
    tris, loops = loop_triangles(skin.data)
    corner = co[tris]
    owner, share = uv_raster.cover(grid, uv_corners(skin.data)[loops])
    face_n = np.cross(corner[:, 1] - corner[:, 0], corner[:, 2] - corner[:, 0])
    face_n /= np.maximum(np.linalg.norm(face_n, axis=1, keepdims=True), 1e-12)
    rows, cols = np.nonzero(owner >= 0)
    tri = owner[rows, cols]
    places = np.einsum("nk,nkj->nj", share[rows, cols], corner[tri])
    zone = ((places[:, 2] > eye_z - HAIRLINE_LOW)
            | ((places[:, 2] > eye_z - HAIRLINE_BACK_LOW) & (places[:, 1] < eye_y - HAIRLINE_BEHIND)))
    rows, cols, tri, places = rows[zone], cols[zone], tri[zone], places[zone]
    normals = face_n[tri]
    views = []
    for k in range(HAIRLINE_AROUND):
        a = 2 * math.pi * k / HAIRLINE_AROUND
        for up in (0.0, math.radians(HAIRLINE_RAISED)):
            views.append(Vector((math.cos(a) * math.cos(up), math.sin(a) * math.cos(up), math.sin(up))))
    view_arr = np.array([tuple(v) for v in views])
    facing = normals @ view_arr.T > HAIRLINE_FACING

    def seen(p: np.ndarray, n: np.ndarray, ok: np.ndarray) -> bool:
        start = Vector(p + n * 0.0003)
        return any(cover.ray_cast(start, views[j], HAIRLINE_REACH)[0] is None for j in np.nonzero(ok)[0])

    covered = np.fromiter((not seen(p, n, ok) for p, n, ok in zip(places, normals, facing)), dtype=bool,
                          count=len(places))
    if not covered.any() or covered.all():
        return {"texels_changed": 0}
    rim = opening_edge(skin)
    rim_points = [rim[i] + (rim[(i + 1) % len(rim)] - rim[i]) * t for i in range(len(rim))
                  for t in np.linspace(0.0, 1.0, max(2, int(np.linalg.norm(rim[(i + 1) % len(rim)] - rim[i]) / 0.0005)),
                                       endpoint=False)]
    # The skin near a bare stretch of the edge is evened in full, also where the cap still covers it, because it shows
    # wherever the cap and the skin cross.
    exposed = np.zeros(len(places), dtype=bool)
    if bare is not None:
        bare_points = [q for q in rim_points if bare(q) and (expose is None or expose(q))]
        rim_points = [q for q in rim_points if not bare(q)]
        if bare_points:
            bare_tree = KDTree(len(bare_points))
            for i, q in enumerate(bare_points):
                bare_tree.insert(q, i)
            bare_tree.balance()
            exposed = np.fromiter((bare_tree.find(q)[2] < HAIRLINE_BARE_REACH for q in places), dtype=bool,
                                  count=len(places))
            covered &= ~exposed
    under = KDTree(int(covered.sum()) + len(rim_points))
    for i, q in enumerate(places[covered]):
        under.insert(q, i)
    for i, q in enumerate(rim_points):
        under.insert(q, int(covered.sum()) + i)
    under.balance()
    free = np.nonzero(~covered)[0]
    gap = np.array([under.find(places[i])[2] for i in free])
    # An exposed texel takes the full change and no shade of a hair's edge.
    gap = np.where(exposed[free], np.minimum(gap, HAIRLINE_BAND), gap)
    clean = free[(gap >= HAIRLINE_CLEAN[0]) & (gap <= HAIRLINE_CLEAN[1])]
    clean_luma = small[rows[clean], cols[clean]] @ LUMA
    clean = clean[clean_luma >= HAIRLINE_DARK * float(np.median(clean_luma))]
    near = free[gap < HAIRLINE_BAND + HAIRLINE_FADE]
    gap_near = gap[gap < HAIRLINE_BAND + HAIRLINE_FADE]
    # Covered texels next to skin that is not covered are evened as if they lay at the hair's edge.
    hidden = np.nonzero(covered)[0]
    open_tree = KDTree(len(free))
    for i, k in enumerate(free):
        open_tree.insert(places[k], i)
    open_tree.balance()
    rim_cover = hidden[np.fromiter((open_tree.find(places[k])[2] < HAIRLINE_COVER_GROW for k in hidden), dtype=bool,
                                   count=len(hidden))] if len(hidden) else hidden
    near = np.concatenate([near, rim_cover])
    gap_near = np.concatenate([gap_near, np.zeros(len(rim_cover))])
    if not len(clean) or not len(near):
        return {"texels_changed": 0}
    source = KDTree(len(clean))
    for i, k in enumerate(clean):
        source.insert(places[k], i)
    source.balance()
    clean_rgb = small[rows[clean], cols[clean]]
    # Under the arch the band's clean ring lies far off, so an exposed texel takes the tone of the nearest skin beyond
    # the band instead, which is the neck.
    neck = free[(gap >= HAIRLINE_BAND + HAIRLINE_FADE) & ~exposed[free]]
    neck_luma = small[rows[neck], cols[neck]] @ LUMA
    neck = neck[neck_luma >= HAIRLINE_DARK * float(np.median(neck_luma))] if len(neck) else neck
    neck_tree = KDTree(len(neck))
    for i, k in enumerate(neck):
        neck_tree.insert(places[k], i)
    neck_tree.balance()
    neck_rgb = small[rows[neck], cols[neck]]
    # On the temples the tone comes from a clean ring further out, beyond the sculpt's painted shadow.
    temple_share = (np.clip((np.abs(normals[:, 0]) - TEMPLE_EDGE_SIDEWAYS + HAIRLINE_TEMPLE_TURN / 2)
                            / HAIRLINE_TEMPLE_TURN, 0.0, 1.0)
                    * np.clip((places[:, 2] - eye_z - HUG_LOW) / HUG_FADE, 0.0, 1.0)
                    * np.clip((places[:, 1] - eye_y + TEMPLE_BEHIND) / HUG_FADE, 0.0, 1.0)
                    * np.clip((np.abs(places[:, 0] - middle_x) - HAIRLINE_TEMPLE_SIDE[0])
                              / (HAIRLINE_TEMPLE_SIDE[1] - HAIRLINE_TEMPLE_SIDE[0]), 0.0, 1.0))
    far = free[(gap >= HAIRLINE_TEMPLE_CLEAN[0]) & (gap <= HAIRLINE_TEMPLE_CLEAN[1])]
    if len(far):
        far_luma = small[rows[far], cols[far]] @ LUMA
        far = far[far_luma >= HAIRLINE_DARK * float(np.median(far_luma))]
    if not len(far):
        temple_share[:] = 0.0
    far_tree = KDTree(max(len(far), 1))
    for i, k in enumerate(far):
        far_tree.insert(places[k], i)
    far_tree.balance()
    far_rgb = small[rows[far], cols[far]]
    far_luma = far_rgb @ LUMA
    temple_band = 0
    exposed_tones, ring_tones, exposed_reach = [], [], []
    # The target tone and the strength of the change on the grid, spread a few texels past the measured ones and
    # smoothed, then scaled up to the full sheet.
    known = np.zeros((grid, grid, 5), dtype=np.float32)
    for k, d in zip(near, gap_near):
        found = source.find_n(places[k], HAIRLINE_SOURCES)
        tone = np.median(clean_rgb[[j for _, j, _ in found]], axis=0)
        if temple_share[k] > 0.0:
            far_found = far_tree.find_n(places[k], HAIRLINE_SOURCES)
            tone = tone + temple_share[k] * (np.median(far_rgb[[j for _, j, _ in far_found]], axis=0) - tone)
            temple_band += 1
        if exposed[k] and len(neck):
            ring_tones.append(float(tone @ LUMA))
            found = neck_tree.find_n(places[k], HAIRLINE_SOURCES)
            tone = np.median(neck_rgb[[j for _, j, _ in found]], axis=0)
            exposed_tones.append(float(tone @ LUMA))
            exposed_reach.append(max(dist for _, _, dist in found))
        t = min(d / HAIRLINE_BAND, 1.0)
        strength = 1.0 if d <= HAIRLINE_BAND else max(0.0, 1.0 - (d - HAIRLINE_BAND) / HAIRLINE_FADE)
        known[rows[k], cols[k]] = (*(tone * (1.0 - HAIRLINE_SHADE * (1.0 - t) ** 2)), strength, 1.0)
    out_there = free[(gap >= HAIRLINE_BAND) & (gap < HAIRLINE_SPOT_REACH)]
    out_there = out_there[places[out_there, 2] > eye_z + HAIRLINE_SPOT_ABOVE]
    spots = 0
    # The spot's tone is measured once for each patch of HAIRLINE_SPOT_PATCH by HAIRLINE_SPOT_PATCH grid texels.
    clean_luma = clean_rgb @ LUMA
    patch_tones: dict[tuple[int, int], np.ndarray] = {}
    far_tones: dict[tuple[int, int], np.ndarray] = {}
    temple_spots = 0
    for k in out_there:
        patch = (int(rows[k]) // HAIRLINE_SPOT_PATCH, int(cols[k]) // HAIRLINE_SPOT_PATCH)
        if patch not in patch_tones:
            found = [j for _, j, _ in source.find_n(places[k], HAIRLINE_SPOT_SOURCES)]
            bright = [j for j in found if clean_luma[j] >= np.median(clean_luma[found])]
            patch_tones[patch] = np.median(clean_rgb[bright], axis=0)
        tone = patch_tones[patch]
        if temple_share[k] > 0.0:
            if patch not in far_tones:
                found = [j for _, j, _ in far_tree.find_n(places[k], HAIRLINE_SPOT_SOURCES)]
                bright = [j for j in found if far_luma[j] >= np.median(far_luma[found])]
                far_tones[patch] = np.median(far_rgb[bright], axis=0)
            tone = tone + temple_share[k] * (far_tones[patch] - tone)
            temple_spots += 1
        tone_luma = float(tone @ LUMA)
        lack = HAIRLINE_SPOT_DARK * tone_luma - float(small[rows[k], cols[k]] @ LUMA)
        if lack > 0.0:
            strength = min(1.0, lack / (HAIRLINE_SPOT_SOFT * tone_luma))
            if known[rows[k], cols[k], 4] > 0.0:
                strength = max(strength, float(known[rows[k], cols[k], 3]))
            known[rows[k], cols[k]] = (*tone, strength, 1.0)
            spots += 1
    # Dark spots on the back of the neck take the neck's tone, whether the hair hides them from a level view or not.
    nape_spots = 0
    if nape is not None and len(neck):
        neck_luma = neck_rgb @ LUMA
        neck_tones: dict[tuple[int, int], np.ndarray] = {}
        for k in np.nonzero(nape(places))[0]:
            patch = (int(rows[k]) // HAIRLINE_SPOT_PATCH, int(cols[k]) // HAIRLINE_SPOT_PATCH)
            if patch not in neck_tones:
                found = [j for _, j, _ in neck_tree.find_n(places[k], HAIRLINE_SPOT_SOURCES)]
                bright = [j for j in found if neck_luma[j] >= np.median(neck_luma[found])]
                neck_tones[patch] = np.median(neck_rgb[bright], axis=0)
            tone = neck_tones[patch]
            tone_luma = float(tone @ LUMA)
            lack = HAIRLINE_SPOT_DARK * tone_luma - float(small[rows[k], cols[k]] @ LUMA)
            if lack > 0.0:
                strength = min(1.0, lack / (HAIRLINE_SPOT_SOFT * tone_luma))
                if known[rows[k], cols[k], 4] > 0.0:
                    strength = max(strength, float(known[rows[k], cols[k], 3]))
                known[rows[k], cols[k]] = (*tone, strength, 1.0)
                nape_spots += 1
    for _ in range(2):
        known = np.stack([box_blur(known[..., c], 1) for c in range(5)], axis=2)
    weight = known[..., 4:5]
    fields = known[..., :4] / np.maximum(weight, 1e-3)
    fields[..., 3:4] *= np.clip(weight * 3.0, 0.0, 1.0)
    up = np.repeat(np.repeat(fields, step, axis=0), step, axis=1)
    up = np.stack([box_blur(up[..., c], step // 2) for c in range(4)], axis=2)
    target_up, strength_up = up[..., :3], up[..., 3]
    # The mean of the skin texels around each texel on the full sheet.
    skin_owner, _ = uv_raster.cover(big, uv_corners(skin.data)[loops])
    mask = (skin_owner >= 0).astype(np.float32)
    del skin_owner
    near_mask = mask * (strength_up > 0.002)
    r = HAIRLINE_DETAIL
    count = np.maximum(box_blur(mask, r), 1e-6)
    changed = near_mask > 0
    for c in range(3):
        local = box_blur(full[..., c] * mask, r) / count
        detail = np.clip(full[..., c] - local, -HAIRLINE_DETAIL_MOST, HAIRLINE_DETAIL_MOST)
        full[..., c] = np.where(changed, full[..., c] + strength_up * (target_up[..., c] + detail - full[..., c]),
                                full[..., c])
    high = np.zeros((grid, grid), dtype=bool)
    high[rows, cols] = places[:, 2] > eye_z + HAIRLINE_SPOT_ABOVE
    high = np.repeat(np.repeat(high, step, axis=0), step, axis=1)
    target_luma = target_up @ LUMA
    lack = HAIRLINE_FINAL_DARK * target_luma - full[..., :3] @ LUMA
    still_dark = changed & high & (lack > 0.0)
    del high
    lift = np.clip(lack[still_dark] / np.maximum(HAIRLINE_SPOT_SOFT * target_luma[still_dark], 1e-4), 0.0, 1.0)
    lift *= np.clip(2.0 * strength_up[still_dark], 0.0, 1.0)
    full[still_dark, :3] += lift[:, None] * (target_up[still_dark] - full[still_dark, :3])
    del target_luma, lack
    full[..., :3] = np.clip(full[..., :3], 0.0, 1.0)
    grown = game_bake.grow(np.concatenate([full[..., :3], mask[..., None]], axis=2), HAIRLINE_GUTTER)
    border = (mask == 0) & (grown[..., 3] > 0.5)
    full[border, :3] = grown[border, :3]
    del grown
    game_bake.write_png(texture_out, full, True)
    return {"texels_measured": int(len(places)), "covered": int(covered.sum()), "near_the_edge": int(len(near)),
            "dark_spot_texels": spots, "nape_spot_texels": nape_spots, "covered_at_the_edge": int(len(rim_cover)),
            "border_texels": int(border.sum()), "still_dark_texels_lifted": int(still_dark.sum()),
            "clean_sources": int(len(clean)), "exposed_under_the_cap": int(exposed.sum()),
            "temple_far_sources": int(len(far)), "temple_band_texels": temple_band,
            "temple_spot_texels_measured": temple_spots,
            "exposed_luma_ring_neck": [round(float(np.median(ring_tones)), 3) if ring_tones else None,
                                       round(float(np.median(exposed_tones)), 3) if exposed_tones else None],
            "exposed_source_reach_mm": round(float(np.median(exposed_reach)) * 1000, 1) if exposed_reach else None,
            "texels_changed": int(changed.sum()),
            "seconds": round(time.time() - t0, 1)}


def match_skin(colour: np.ndarray, masks: dict, places, skin: bpy.types.Object, texture: Path) -> dict:
    """Bring the skin on the ears, the nape's arch and the cap beside the ears to the tone of the head texture where
    they join it."""
    from mathutils.geometry import barycentric_transform
    image = bpy.data.images.load(str(texture))
    image.colorspace_settings.name = "sRGB"
    big = image.size[0]
    pixels = np.empty(big * big * 4, dtype=np.float32)
    image.pixels.foreach_get(pixels)
    bpy.data.images.remove(image)
    skin_rgb = pixels.reshape(big, big, 4)[..., :3]
    co = world_vertices(skin)
    tris, loops = loop_triangles(skin.data)
    tree = BVHTree.FromPolygons(co.tolist(), tris.tolist())
    uvs = uv_corners(skin.data)[loops]
    unit = (Vector((1.0, 0.0, 0.0)), Vector((0.0, 1.0, 0.0)), Vector((0.0, 0.0, 1.0)))
    report = {}
    for name, mask in masks.items():
        rows, cols = np.nonzero(mask)
        if not len(rows):
            continue
        where = places(rows, cols)
        joined, uv_at = [], []
        for k, p in enumerate(where):
            loc, _, tri, _ = tree.find_nearest(Vector(p), SKIN_JOIN)
            if loc is None:
                continue
            a, b, c = (Vector(co[v]) for v in tris[tri])
            w = np.array(barycentric_transform(loc, a, b, c, *unit))
            joined.append(k)
            uv_at.append(w @ uvs[tri])
        if len(joined) < SKIN_JOIN_SOURCES:
            report[name] = {"texels": int(len(rows)), "join_texels": len(joined)}
            continue
        joined = np.array(joined)
        uv_at = np.array(uv_at)
        skin_c = skin_rgb[np.clip((uv_at[:, 1] * big).astype(int), 0, big - 1),
                          np.clip((uv_at[:, 0] * big).astype(int), 0, big - 1)]
        skin_luma = skin_c @ LUMA
        bright = skin_luma > max(SKIN_JOIN_DARK, SKIN_JOIN_RELATIVE * float(np.median(skin_luma)))
        if bright.sum() < SKIN_JOIN_SOURCES:
            report[name] = {"texels": int(len(rows)), "join_texels": int(bright.sum())}
            continue
        joined, skin_c = joined[bright], skin_c[bright]
        own = colour[rows[joined], cols[joined], :3]
        gain = np.clip(np.median(skin_c, axis=0) / np.maximum(np.median(own, axis=0), 1e-3), 0.5, 2.0)
        colour[rows, cols, :3] *= gain
        rest = skin_c - own * gain
        kd = KDTree(len(joined))
        for i, k in enumerate(joined):
            kd.insert(where[k], i)
        kd.balance()
        shifted = 0
        for k in range(len(rows)):
            found = kd.find_n(Vector(where[k]), SKIN_JOIN_SOURCES)
            fade = 1.0 - found[0][2] / SKIN_JOIN_FADE
            if fade > 0.0:
                colour[rows[k], cols[k], :3] += fade * np.median(rest[[j for _, j, _ in found]], axis=0)
                shifted += 1
        colour[rows, cols, :3] = np.clip(colour[rows, cols, :3], 0.0, 1.0)
        report[name] = {"texels": int(len(rows)), "join_texels": int(len(joined)), "gain": gain.round(3).tolist(),
                        "texels_shifted_near_the_join": shifted}
    return report


def grown_mask(mask: np.ndarray, steps: int) -> np.ndarray:
    """A mask grown by `steps` texels in the four directions."""
    out = mask.copy()
    for _ in range(steps):
        g = out.copy()
        g[1:] |= out[:-1]
        g[:-1] |= out[1:]
        g[:, 1:] |= out[:, :-1]
        g[:, :-1] |= out[:, 1:]
        out = g
    return out


LUMA = np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)


def darker(rgb: np.ndarray, middle: float) -> np.ndarray:
    """The hair's sRGB colours made darker and a little greyer, with the highlights kept brighter and warmer."""
    lum = np.maximum(rgb @ LUMA, 1e-4)
    rise = np.clip(lum / middle, 0.0, None)
    factor = np.clip(HAIR_DARKEN * rise ** (HAIR_CONTRAST - 1.0), HAIR_DARKEN_RANGE[0], HAIR_DARKEN_RANGE[1])
    out = rgb * factor[..., None]
    grey = HAIR_GREY * (1.0 - np.clip(rise - 1.0, 0.0, 1.0))
    return out + grey[..., None] * ((out @ LUMA)[..., None] - out)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--head", required=True, help="the head saved by head_bake.py")
    parser.add_argument("--body", required=True)
    parser.add_argument("--detail", required=True)
    parser.add_argument("--sculpt", required=True)
    parser.add_argument("--strands", help="the folder of hair_strands.py's sheet")
    parser.add_argument("--head-texture", help="the head's colour PNG, for the pictures")
    parser.add_argument("--out", required=True)
    parser.add_argument("--name", required=True)
    parser.add_argument("--size", type=int, default=4096)
    parser.add_argument("--samples", type=int, default=16)
    parser.add_argument("--ao-samples", type=int, default=64)
    parser.add_argument("--seed", type=int, default=11)
    args = parser.parse_args(kb_common.script_args())
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    started = time.time()
    rng = np.random.default_rng(args.seed)
    kb_common.enable_kotorblender()
    bpy.ops.wm.open_mainfile(filepath=str(Path(args.head).resolve()))
    scene = bpy.context.scene
    report: dict = {"head": str(Path(args.head).resolve()), "seed": args.seed, "size": args.size}

    # Hang the head on the body's headhook.
    head_names = {o.name for o in bpy.data.objects}
    root = next(o for o in bpy.data.objects if o.parent is None and o.type == "EMPTY" and o.name.lower() == "p_bastilah")
    body_objects = pose_guides.import_model(Path(args.body).resolve())
    hook = next(o for o in body_objects if o.name.lower().split(".")[0] == "headhook")
    root.parent = hook
    root.matrix_parent_inverse = Matrix.Identity(4)
    root.matrix_basis = Matrix.Identity(4)
    bpy.context.view_layer.update()
    for obj in body_objects:
        obj.hide_render = True

    skin = bpy.data.objects[SKIN]
    skin_co = world_vertices(skin)
    eye_z = float(np.mean([bpy.data.objects[n].matrix_world.translation.z for n in ("eyeLA", "eyeRA")]))
    top = skin_co[skin_co[:, 2] > eye_z - 0.02]
    centre = Vector(top.mean(0))
    skin_tree = tree_of(skin)

    detail = Path(args.detail).resolve()
    hair_src = load_part(detail, f"{args.sculpt}-hair")
    gold_src = load_part(detail, f"{args.sculpt}-gold")
    bpy.context.view_layer.update()
    middle_x = float(skin_co[:, 0].mean())
    # The ledge at the top of the neck under the nape's arch, before anything is built on the skin.
    report["nape_ledge"] = flatten_nape_ledge(skin, skin_tree, middle_x, float(centre.y), eye_z)
    print(f"[head_hair] nape ledge {json.dumps(report['nape_ledge'])}", flush=True)
    skin_co = world_vertices(skin)
    skin_tree = tree_of(skin)
    report["diagonal_lock"] = drop_lock(hair_src, middle_x, eye_z)
    print(f"[head_hair] diagonal lock {json.dumps(report['diagonal_lock'])}", flush=True)

    t = time.time()
    flow = Flow(hair_src, rng)
    report["flow"] = flow.read | {"seconds": round(time.time() - t, 1)}
    print(f"[head_hair] flow {json.dumps(report['flow'])}", flush=True)

    # The shell and the gold.
    t = time.time()
    shell = remeshed(hair_src, "hair-shell", SHELL_THICKEN, SHELL_VOXEL, SHELL_TRIANGLES, True, report)
    gold = remeshed(gold_src, "hair-gold", 0.0, GOLD_VOXEL, GOLD_TRIANGLES)
    report["shell_triangles"] = sum(len(poly.vertices) - 2 for poly in shell.data.polygons)
    report["gold_triangles"] = sum(len(poly.vertices) - 2 for poly in gold.data.polygons)
    report["remesh_seconds"] = round(time.time() - t, 1)
    print(f"[head_hair] shell {report['shell_triangles']} gold {report['gold_triangles']} triangles", flush=True)
    eye_y = float(np.mean([bpy.data.objects[n].matrix_world.translation.y for n in ("eyeLA", "eyeRA")]))

    def in_window(m: np.ndarray) -> np.ndarray:
        return ((m[:, 2] > eye_z + 0.005) & (m[:, 2] < eye_z + HUG_HIGH) & (np.abs(m[:, 0] - middle_x) < HUG_SIDE)
                & (m[:, 1] > eye_y - TEMPLE_BEHIND))

    report["bridges"] = drop_bridges(shell, tree_of(hair_src), middle_x, eye_y, eye_z)
    print(f"[head_hair] bridges {json.dumps(report['bridges'])}", flush=True)
    report["forehead"] = {"small_pieces_dropped": drop_crumbs(shell, WINDOW_PIECE, in_window)}
    report["forehead"]["edges"] = smooth_edges(
        shell, lambda p: p.z < eye_z + LOCK_TOP and abs(p.x - middle_x) > LOCK_SIDE and p.y > LOCK_FRONT)
    report["forehead"]["lock_surface"] = smooth_lock_surface(shell, middle_x, eye_z)
    report["forehead"] |= hug_forehead(shell, skin_tree, middle_x, eye_y, eye_z)
    report["forehead"]["temple_edges"] = rest_temple_edges(shell, skin_tree, middle_x, eye_y, eye_z)
    sway = Sway(gold_src, skin_tree, eye_z)
    report["groove"] = groove(shell, skin_tree, middle_x, float(centre.y), sway.rings, eye_z)
    print(f"[head_hair] groove {json.dumps(report['groove'])}", flush=True)
    face_src = load_part(detail, f"{args.sculpt}-face")
    bpy.context.view_layer.update()
    report["nape"] = nape_split(shell, middle_x, float(centre.y))
    print(f"[head_hair] nape {json.dumps(report['nape'])}", flush=True)

    # The cap over the skin's opening under the hair. It is built before the skirt, so that the skirt can reach
    # down onto it where the shell's edge hangs over the opening.
    edge = opening_edge(skin)
    cap, report["cap"] = scalp_cap(edge, np.array(centre), tree_of(face_src), tree_of(shell))
    print(f"[head_hair] cap {json.dumps(report['cap'])}", flush=True)

    # The ears, from the sculpt's face part, and a cap that leaves them free.
    t = time.time()
    ears, report["ears"] = ear_pieces(face_src, skin_tree, middle_x, eye_y, eye_z)
    report["ears"]["cap_points_moved"] = clear_ears(cap, len(edge), report["ears"], middle_x)
    report["ears"]["seconds"] = round(time.time() - t, 1)
    print(f"[head_hair] ears {json.dumps(report['ears'])}", flush=True)

    report["cap"]["front"] = lift_cap_front(cap, tree_of(shell), eye_y)
    print(f"[head_hair] cap front {json.dumps(report['cap']['front'])}", flush=True)
    if report["nape"].get("edge_z") is not None:
        report["cap"]["nape"] = nape_cap(cap, edge, skin_tree, middle_x, float(centre.y), report["nape"]["edge_z"])
        print(f"[head_hair] cap nape {json.dumps(report['cap']['nape'])}", flush=True)
    report["forehead"]["skirt"] = skirt(shell, skin_tree, tree_of(cap), centre, middle_x, eye_y, eye_z)
    skirt_triangles = report["forehead"]["skirt"]["triangles"]
    print(f"[head_hair] forehead {json.dumps(report['forehead'])}", flush=True)

    def in_front(p: Vector) -> bool:
        above = p.z - eye_z
        return FRONT_LOW < above < FRONT_HIGH and abs(p.x - middle_x) < HUG_SIDE and p.y > eye_y - TEMPLE_BEHIND

    # The guide curves and the cards.
    t = time.time()
    report["gold_rings"] = [{"centre_mm": (np.array(c) * 1000).round(1).tolist(), "axis": np.array(a).round(2).tolist()}
                            for c, a in sway.rings]
    shell_tree = tree_of(shell)
    curves = guide_curves(shell_tree, flow, centre, rng)
    lengths = [sum((c[k + 1] - c[k]).length for k in range(len(c) - 1)) for c in curves]
    clasp_co = world_vertices(gold_src)
    clasp_co = clasp_co[clasp_co[:, 2] > eye_z]
    clasp = KDTree(len(clasp_co))
    for i, q in enumerate(clasp_co):
        clasp.insert(q, i)
    clasp.balance()
    def in_locks(p: Vector) -> bool:
        return p.z < eye_z + LOCK_TOP and abs(p.x - middle_x) > LOCK_SIDE and p.y > LOCK_FRONT

    def over_fine_points(p: Vector) -> bool:
        return in_locks(p) and p.y > eye_y - FINE_BEHIND

    card_verts, card_faces, card_uv, card_free, joins, hanging, dropped = build_cards(
        curves, shell_tree, sway, centre, rng, in_front, clasp, open_edge_tree(shell), in_locks, over_fine_points)
    report["cards"] = {"count": len(curves) - sum(dropped.values()), "dropped": dropped, "hanging": hanging,
                       "triangles": 2 * len(card_faces),
                       "length_mm_10_50_90": (np.percentile(lengths, [10, 50, 90]) * 1000).round(1).tolist(),
                       "seconds": round(time.time() - t, 1)}
    print(f"[head_hair] cards {json.dumps(report['cards'])}", flush=True)

    # One object of the shell, the cap, the ears and the gold, unwrapped into the top half of the sheet.
    shell_faces, shell_verts = len(shell.data.polygons), len(shell.data.vertices)
    cap_faces, cap_verts = len(cap.data.polygons), len(cap.data.vertices)
    ear_faces, ear_verts = (len(ears.data.polygons), len(ears.data.vertices)) if ears else (0, 0)
    gold_faces = len(gold.data.polygons)
    parts = [shell, cap] + ([ears] if ears else []) + [gold]
    for part in parts[1:]:
        for layer in list(part.data.uv_layers):
            part.data.uv_layers.remove(layer)
        for attribute in [a.name for a in part.data.color_attributes]:
            part.data.color_attributes.remove(part.data.color_attributes[attribute])
        with game_bake.edit([shell, part]):
            bpy.context.view_layer.objects.active = shell
            bpy.ops.object.join()
    solid = shell
    solid.name = "hair-solid"
    gold_flag = np.zeros(len(solid.data.polygons), dtype=bool)
    gold_flag[len(solid.data.polygons) - gold_faces:] = True
    ear_flag = np.zeros(len(solid.data.polygons), dtype=bool)
    ear_flag[shell_faces + cap_faces:shell_faces + cap_faces + ear_faces] = True
    skirt_flag = np.zeros(len(solid.data.polygons), dtype=bool)
    skirt_flag[shell_faces - skirt_triangles:shell_faces] = True
    cap_flag = np.zeros(len(solid.data.polygons), dtype=bool)
    cap_flag[shell_faces:shell_faces + cap_faces] = True
    # Where each part's faces lie in the saved HAIR, first to last plus one, for checks of single faces later.
    report["face_ranges"] = {"shell": [0, shell_faces], "skirt": [shell_faces - skirt_triangles, shell_faces],
                             "cap": [shell_faces, shell_faces + cap_faces],
                             "ears": [shell_faces + cap_faces, shell_faces + cap_faces + ear_faces],
                             "gold": [len(solid.data.polygons) - gold_faces, len(solid.data.polygons)]}
    # The cap and the ears are held still with the head.
    cap_vertex = np.zeros(len(solid.data.vertices), dtype=bool)
    cap_vertex[shell_verts:shell_verts + cap_verts + ear_verts] = True
    if not solid.data.uv_layers:
        solid.data.uv_layers.new(name="UVMap")
    report["packing"] = pack_top_half(solid, slice(shell_faces, shell_faces + cap_faces),
                                      slice(shell_faces + cap_faces, shell_faces + cap_faces + ear_faces) if ear_faces else None)

    # The Cycles bakes of the shell and the gold.
    t = time.time()
    scene.render.engine = "CYCLES"
    report["device"] = game_bake.use_gpu()
    scene.cycles.samples = args.samples
    size = args.size
    maps = {"colour": ("DIFFUSE", True), "normal": ("NORMAL", False), "roughness": ("ROUGHNESS", False)}
    images = {key: game_bake.new_image(f"hair-{key}", size, colour) for key, (_, colour) in maps.items()}
    mat = bpy.data.materials.new("hair-bake")
    mat.use_nodes = True
    solid.data.materials.append(mat)
    for obj in scene.objects:
        if obj.type == "MESH" and obj not in (solid, hair_src, gold_src, face_src):
            obj.hide_render = True
    report["sources_made_not_metal"] = sum(without_metal(o) for o in (hair_src, gold_src, face_src))
    for key, (kind, _) in maps.items():
        game_bake.bake_node(solid, images[key])
        with game_bake.edit([solid, hair_src, gold_src, face_src]):
            bpy.context.view_layer.objects.active = solid
            kwargs = {"type": kind, "use_selected_to_active": True, "cage_extrusion": CAGE, "max_ray_distance": REACH,
                      "margin": 0, "use_clear": True, "target": "IMAGE_TEXTURES"}
            if kind == "DIFFUSE":
                kwargs["pass_filter"] = {"COLOR"}
            if kind == "NORMAL":
                kwargs["normal_space"] = "TANGENT"
            bpy.ops.object.bake(**kwargs)
    # The ears bake again from the face part alone, so that a lock of hair in front of an ear does not paint it.
    ear_images = {}
    if ear_faces:
        for key, (kind, colour_flag) in maps.items():
            ear_images[key] = game_bake.new_image(f"ear-{key}", size, colour_flag)
            game_bake.bake_node(solid, ear_images[key])
            with game_bake.edit([solid, face_src]):
                bpy.context.view_layer.objects.active = solid
                kwargs = {"type": kind, "use_selected_to_active": True, "cage_extrusion": CAGE,
                          "max_ray_distance": REACH, "margin": 0, "use_clear": True, "target": "IMAGE_TEXTURES"}
                if kind == "DIFFUSE":
                    kwargs["pass_filter"] = {"COLOR"}
                if kind == "NORMAL":
                    kwargs["normal_space"] = "TANGENT"
                bpy.ops.object.bake(**kwargs)
    hair_src.hide_render = True
    gold_src.hide_render = True
    face_src.hide_render = True
    skin.hide_render = False
    scene.cycles.samples = args.ao_samples
    images["ao"] = game_bake.new_image("hair-ao", size, False)
    game_bake.bake_node(solid, images["ao"])
    with game_bake.edit([solid]):
        bpy.ops.object.bake(type="AO", use_selected_to_active=False, margin=0, use_clear=True, target="IMAGE_TEXTURES")
    report["bake_seconds"] = round(time.time() - t, 1)
    colour = game_bake.read(images["colour"], size)
    normal = game_bake.read(images["normal"], size)
    rough = game_bake.read(images["roughness"], size)
    ao = game_bake.read(images["ao"], size)
    report["texels_baked"] = int((colour[..., 3] > 0.5).sum())
    # A check that every face of the shell and the gold landed on baked texels in the top half.
    uv_check = uv_corners(solid.data)
    starts = np.empty(len(solid.data.polygons), dtype=np.int64)
    solid.data.polygons.foreach_get("loop_start", starts)
    counts = np.empty(len(solid.data.polygons), dtype=np.int64)
    solid.data.polygons.foreach_get("loop_total", counts)
    middle = np.add.reduceat(uv_check, starts) / counts[:, None]
    px = np.clip((middle * size).astype(int), 0, size - 1)
    report["solid_faces_unbaked"] = int((colour[px[:, 1], px[:, 0], 3] <= 0.5).sum())
    report["solid_faces_below_half"] = int((middle[:, 1] < 0.5).sum())
    print(f"[head_hair] solid faces {len(starts)}, unbaked {report['solid_faces_unbaked']}, "
          f"below the top half {report['solid_faces_below_half']}", flush=True)

    # The gold is metal.
    solid_tris, solid_loops = loop_triangles(solid.data)
    solid.data.calc_loop_triangles()
    tri_face = np.empty(len(solid.data.loop_triangles), dtype=np.int64)
    solid.data.loop_triangles.foreach_get("polygon_index", tri_face)
    # The head's surface that the nape's arch slides along: the game skin and the cap over its opening.
    skin_tris, _ = loop_triangles(skin.data)
    head_surface = BVHTree.FromPolygons(np.concatenate([skin_co, world_vertices(solid)]).tolist(),
                                        np.concatenate([skin_tris, solid_tris[cap_flag[tri_face]] + len(skin_co)]).tolist())
    uv = uv_corners(solid.data)
    owner, share = uv_raster.cover(size, uv[solid_loops])
    covered = owner >= 0
    metal = np.zeros((size, size), dtype=np.float32)
    metal[covered] = gold_flag[tri_face[owner[covered]]]
    on_ear = np.zeros((size, size), dtype=bool)
    on_ear[covered] = ear_flag[tri_face[owner[covered]]]
    on_cap = np.zeros((size, size), dtype=bool)
    on_cap[covered] = cap_flag[tri_face[owner[covered]]]
    on_skirt = np.zeros((size, size), dtype=bool)
    on_skirt[covered] = skirt_flag[tri_face[owner[covered]]]
    for key, pixels in (("colour", colour), ("normal", normal), ("roughness", rough)):
        if key in ear_images:
            pixels[on_ear] = game_bake.read(ear_images[key], size)[on_ear]
            bpy.data.images.remove(ear_images[key])

    # New colours for the texels of the shell and the cap that caught skin or nothing, and for unbaked gold
    # and ears.
    corner = world_vertices(solid)[solid_tris]  # (T, 3, 3)

    def places(rows: np.ndarray, cols: np.ndarray) -> np.ndarray:
        return np.einsum("nk,nkj->nj", share[rows, cols], corner[owner[rows, cols]])

    # The cap's texels under the nape's arch are skin. They start as the ears' median skin, with a flat normal and no
    # shading, because their shading was baked while the hair still covered them. They take the head texture's tone
    # below.
    on_nape = np.zeros((size, size), dtype=bool)
    if report["nape"].get("edge_z") is not None and on_cap.any():
        cap_rows, cap_cols = np.nonzero(on_cap)
        at = places(cap_rows, cap_cols)
        cap_side = at[:, 0] - middle_x
        under = ((np.abs(cap_side) < NAPE_SIDE + NAPE_REACH) & (at[:, 1] < centre.y)
                 & (at[:, 2] < report["nape"]["edge_z"] + nape_rise(cap_side) + NAPE_MARGIN))
        on_nape[cap_rows[under], cap_cols[under]] = True
        ear_known = on_ear & (colour[..., 3] > 0.5)
        if ear_known.any():
            colour[on_nape] = np.median(colour[ear_known], axis=0)
            rough[on_nape] = np.median(rough[ear_known], axis=0)
        colour[on_nape, 3] = 1.0
        normal[on_nape] = (0.5, 0.5, 1.0, 1.0)
        ao[on_nape] = (1.0, 1.0, 1.0, 1.0)
    report["nape"]["cap_texels_of_skin"] = int(on_nape.sum())
    # The cap's texels next to each ear are skin too, because the cap shows in the crease along the ear's root.
    on_ear_cap = np.zeros((size, size), dtype=bool)
    ear_tree = None
    if ear_faces:
        ear_tree = BVHTree.FromPolygons(world_vertices(solid).tolist(), solid_tris[ear_flag[tri_face]].tolist())
        cap_rows, cap_cols = np.nonzero(on_cap & ~on_nape)
        if len(cap_rows):
            near = np.fromiter((ear_tree.find_nearest(Vector(p), EAR_CAP_REACH)[0] is not None
                                for p in places(cap_rows, cap_cols)), dtype=bool, count=len(cap_rows))
            on_ear_cap[cap_rows[near], cap_cols[near]] = True
        ear_known = on_ear & (colour[..., 3] > 0.5)
        if on_ear_cap.any() and ear_known.any():
            colour[on_ear_cap] = np.median(colour[ear_known], axis=0)
            rough[on_ear_cap] = np.median(rough[ear_known], axis=0)
            colour[on_ear_cap, 3] = 1.0
            normal[on_ear_cap] = (0.5, 0.5, 1.0, 1.0)
            ao[on_ear_cap] = (1.0, 1.0, 1.0, 1.0)
    report["ears"]["cap_texels_of_skin"] = int(on_ear_cap.sum())
    on_skin = on_ear | on_nape | on_ear_cap
    baked = colour[..., 3] > 0.5
    on_gold = metal > 0.5
    on_hair = covered & ~on_gold & ~on_skin
    caught_skin = (baked & on_hair & (colour[..., 2] > SKIN_BLUE_RED * colour[..., 0])
                   & (colour[..., 0] > SKIN_RED))
    # The skirt's bake caught the underside of the roll or the forehead, and showed as a lighter square under the
    # roll and a dark tab at her right temple. Its texels take the colour, the roughness and the shading of the
    # nearest texel of the shell itself, so the skirt continues the edge above it, and a flat normal.
    good_hair = on_hair & baked & ~caught_skin & ~on_skirt
    ear_hair = on_ear & baked & (colour[..., 2] <= SKIN_BLUE_RED * colour[..., 0])
    gold_hair = (on_gold & baked & (colour[..., 1] < GOLD_GREEN_RED * colour[..., 0])
                 & (colour[..., :3] @ LUMA < GOLD_DARK))
    t = time.time()
    report["texels_refilled"] = {
        "hair_caught_skin": int(caught_skin.sum()),
        "hair_unbaked": int((on_hair & ~baked).sum()),
        "skirt_texels": int(on_skirt.sum()),
        "skirt_shading_filled": nearest_fill(on_skirt, good_hair, places, [ao]),
        "hair_filled": nearest_fill(on_hair & ~good_hair, good_hair, places, [colour, rough]),
        "gold_hair_coloured": int(gold_hair.sum()),
        "gold_filled": nearest_fill(on_gold & (~baked | gold_hair), on_gold & baked & ~gold_hair, places,
                                    [colour, rough]),
        "ear_texels": int(on_ear.sum()),
        "ear_hair_coloured": int(ear_hair.sum()),
        "ear_filled": nearest_fill(on_ear & (~baked | ear_hair), on_ear & baked & ~ear_hair, places, [colour, rough],
                                   EAR_FILL_NEAREST),
    }
    normal[on_skirt] = (0.5, 0.5, 1.0, 1.0)
    if on_ear.any():
        # Ear texels whose baked normal points into the ear, then a soft blur of the ears' colour.
        inverted = on_ear & (normal[..., 2] * 2.0 - 1.0 < EAR_NORMAL_LEAST)
        report["texels_refilled"]["ear_normals_inverted"] = nearest_fill(
            inverted, on_ear & ~inverted & baked, places, [normal, colour, rough], EAR_FILL_NEAREST)
        ear_rows_at, ear_cols_at = np.nonzero(on_ear)
        ear_at = places(ear_rows_at, ear_cols_at)
        for side in (ear_at[:, 0] < middle_x, ear_at[:, 0] >= middle_x):
            if side.any():
                colour[ear_rows_at[side], ear_cols_at[side], :3] = surface_blur(
                    ear_at[side], colour[ear_rows_at[side], ear_cols_at[side], :3], EAR_SOFTEN_CELL, EAR_SOFTEN)
        report["texels_refilled"]["ear_texels_softened"] = int(on_ear.sum())
    report["texels_refilled"]["seconds"] = round(time.time() - t, 1)
    print(f"[head_hair] refilled {json.dumps(report['texels_refilled'])}", flush=True)

    half = size // 2
    folder = Path(args.strands).resolve() if args.strands else None
    if folder is not None and (folder / "hair_strands.png").exists():
        strands = {"colour": read_png(folder / "hair_strands.png", size, half, True),
                   "normal": read_png(folder / "hair_strands_n.png", size, half, False),
                   "rm": read_png(folder / "hair_strands_rm.png", size, half, False)}
        report["strands"] = str(folder)
    else:
        strands = fallback_strands(size, half, rng)
        report["strands"] = "plain stand-in strands"

    # The underside of the roll, as the game shows it from the front: the cap's front and the skirt in the forehead
    # area. Its colour comes from the shell's own texels that caught hair.
    t = time.time()
    shell_hair = good_hair & ~on_cap
    rows_c, cols_c = np.nonzero(((on_cap & ~on_nape & ~on_ear_cap) | on_skirt))
    at = places(rows_c, cols_c)
    area = ((at[:, 2] > eye_z + HUG_LOW - UNDERSIDE_BELOW)
            & (np.abs(at[:, 0] - middle_x) < HUG_SIDE) & (at[:, 1] > eye_y - CAP_FRONT[1]))
    skirt_here = area & on_skirt[rows_c, cols_c]
    cap_top = max(eye_z + HUG_HIGH, float(at[skirt_here, 2].max()) if skirt_here.any() else 0.0)
    zone = area & ((at[:, 2] < cap_top) | on_skirt[rows_c, cols_c])
    underside = np.zeros((size, size), dtype=bool)
    underside[rows_c[zone], cols_c[zone]] = True
    underside_top = float(at[zone, 2].max()) if zone.any() else eye_z + HUG_HIGH
    # The shell's texels near the underside blend into it.
    rows_s, cols_s = np.nonzero(shell_hair)
    at = places(rows_s, cols_s)
    zone = ((at[:, 2] > eye_z + HUG_LOW - UNDERSIDE_BELOW)
            & (at[:, 2] < max(eye_z + HUG_HIGH, underside_top) + UNDERSIDE_BLEND)
            & (np.abs(at[:, 0] - middle_x) < HUG_SIDE) & (at[:, 1] > eye_y - CAP_FRONT[1] - UNDERSIDE_BLEND))
    rows_s, cols_s, at = rows_s[zone], cols_s[zone], at[zone]
    strength = underside.astype(np.float32)
    blend = np.zeros((size, size), dtype=bool)
    if underside.any() and len(at):
        u_rows, u_cols = np.nonzero(underside)
        u_at = places(u_rows, u_cols)[::4]
        u_tree = KDTree(len(u_at))
        for i, q in enumerate(u_at):
            u_tree.insert(q, i)
        u_tree.balance()
        reach = np.array([u_tree.find(q)[2] for q in at])
        close = reach < UNDERSIDE_BLEND
        ramp = 1.0 - reach[close] / UNDERSIDE_BLEND
        blend[rows_s[close], cols_s[close]] = True
        strength[rows_s[close], cols_s[close]] = ramp * ramp * (3.0 - 2.0 * ramp)

    def round_the_roll(p: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
        across = np.arctan2(p[:, 0] - centre.x, p[:, 1] - centre.y) * UNDERSIDE_RADIUS / STREAK_WIDTH
        return across, (p[:, 2] - eye_z - HUG_LOW + UNDERSIDE_BELOW) / (0.8 * STRIP_LENGTH)

    report["underside"] = streaked_fill(colour, normal, underside | blend, shell_hair & ~blend, places,
                                        strands["colour"], round_the_roll, strength)
    report["underside"]["shell_texels_blended"] = int(blend.sum())
    report["underside"]["top_above_the_eyes_mm"] = round((underside_top - eye_z) * 1000, 1)
    report["underside"]["cap_top_above_the_eyes_mm"] = round((cap_top - eye_z) * 1000, 1)
    report["underside"]["seconds"] = round(time.time() - t, 1)
    print(f"[head_hair] underside {json.dumps(report['underside'])}", flush=True)
    # The centre division, between the gold rings and the crown.
    t = time.time()
    division = np.zeros((size, size), dtype=bool)
    if sway.rings:
        low = max(float(c[2]) for c, _ in sway.rings) + GROOVE_ABOVE
        rows_c, cols_c = np.nonzero(on_hair & ~on_cap & ~on_skirt)
        at = places(rows_c, cols_c)
        zone = ((np.abs(at[:, 0] - middle_x) < GROOVE_SIDE) & (at[:, 1] < centre.y) & (at[:, 2] > low)
                & (at[:, 2] < eye_z + GROOVE_TOP))
        division[rows_c[zone], cols_c[zone]] = True

    def out_from_the_middle(p: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
        return (p[:, 2] - eye_z) / STREAK_WIDTH, np.abs(p[:, 0] - middle_x) / (0.8 * STRIP_LENGTH)

    report["division"] = streaked_fill(colour, normal, division, shell_hair & ~division, places, strands["colour"],
                                       out_from_the_middle)
    report["division"]["seconds"] = round(time.time() - t, 1)
    print(f"[head_hair] division {json.dumps(report['division'])}", flush=True)
    # The shell's bright streaks where cards lie over it, checked on a grid of STREAK_GRID texels.
    t = time.time()
    report["streaks_under_cards"] = {"texels": 0}
    if card_faces:
        card_tree = BVHTree.FromPolygons([tuple(v) for v in card_verts], [tuple(f) for f in card_faces])
        rows_s, cols_s = np.nonzero(shell_hair)
        sample = (rows_s % STREAK_GRID == 0) & (cols_s % STREAK_GRID == 0)
        near = np.fromiter((card_tree.find_nearest(Vector(p), STREAK_CARD_REACH)[0] is not None
                            for p in places(rows_s[sample], cols_s[sample])), dtype=bool, count=int(sample.sum()))
        block = np.zeros((size // STREAK_GRID + 1, size // STREAK_GRID + 1), dtype=bool)
        block[rows_s[sample][near] // STREAK_GRID, cols_s[sample][near] // STREAK_GRID] = True
        grid = np.arange(size) // STREAK_GRID
        under_cards = shell_hair & block[grid[:, None], grid[None, :]]
        luma = colour[..., :3] @ LUMA
        median = float(np.median(luma[shell_hair]))
        bright = under_cards & (luma > median)
        colour[bright, :3] *= ((median + (luma[bright] - median) * STREAK_KEEP) / luma[bright])[:, None]
        report["streaks_under_cards"] = {"texels": int(bright.sum()), "median_luma": round(median, 3),
                                         "seconds": round(time.time() - t, 1)}
    print(f"[head_hair] streaks under cards {json.dumps(report['streaks_under_cards'])}", flush=True)

    # The skin next to the hair's edge, in a copy of the head's colour texture. The ears do not count as cover, and
    # nor do the cap's faces that are skin, under the nape's arch and beside the ears. In a test with the cap bent to
    # continue the neck, the step shaded a spot of the neck at the opening's edge under the arch, and the skin tone
    # then carried that spot onto the cap. The cover is the hair as it will stand, with the nape's arch raised, so the
    # skin that the arch shows is evened too.
    head_colour = None
    if args.head_texture:
        solid_tri_verts, _ = loop_triangles(solid.data)
        nape_z = report["nape"].get("edge_z")
        mid = world_vertices(solid)[solid_tri_verts].mean(1)
        skin_cap = np.zeros(len(mid), dtype=bool)
        if nape_z is not None:
            skin_cap |= ((np.abs(mid[:, 0] - middle_x) < NAPE_SIDE + NAPE_REACH) & (mid[:, 1] < centre.y)
                         & (mid[:, 2] < nape_z + nape_rise(mid[:, 0] - middle_x) + NAPE_MARGIN))
        if ear_tree is not None:
            skin_cap |= np.fromiter((ear_tree.find_nearest(Vector(p), EAR_CAP_REACH)[0] is not None for p in mid),
                                    dtype=bool, count=len(mid))
        skin_cap &= cap_flag[tri_face]
        not_ear = ~ear_flag[tri_face] & ~skin_cap
        report["cap_faces_not_cover"] = int(skin_cap.sum())
        cover_co = world_vertices(solid)
        if nape_z is not None:
            shell_only = np.zeros(len(cover_co), dtype=bool)
            shell_only[:shell_verts] = True
            nape_lift(cover_co, shell_only, head_surface, middle_x, float(centre.y), report["nape"]["edge_z"], centre,
                      sway.rings)
        cover = BVHTree.FromPolygons(cover_co.tolist(), solid_tri_verts[not_ear].tolist())
        head_colour = out / Path(args.head_texture).name

        def bare(q: np.ndarray) -> bool:
            """Under the arch and along the ears the opening's edge is bare skin, so it gets no shadow of a hair's
            edge."""
            if ear_tree is not None and ear_tree.find_nearest(Vector(q), EAR_CAP_REACH)[0] is not None:
                return True
            return under_arch(q)

        def under_arch(q: np.ndarray) -> bool:
            """Under the arch the hair no longer reaches the opening's edge."""
            if nape_z is None:
                return False
            s = float(q[0] - middle_x)
            return (abs(s) < NAPE_SIDE and q[1] < centre.y
                    and q[2] < nape_z + float(nape_rise(np.array([s]))[0]) - NAPE_BARE)

        def nape_skin(p: np.ndarray) -> np.ndarray:
            """The back of the neck around the arch, where dark spots take the neck's tone."""
            if nape_z is None:
                return np.zeros(len(p), dtype=bool)
            return ((np.abs(p[:, 0] - middle_x) < NAPE_SIDE + NAPE_SPOT_SIDE) & (p[:, 1] < centre.y)
                    & (p[:, 2] > nape_z - NAPE_SPOT_BELOW) & (p[:, 2] < nape_z + NAPE_RISE + NAPE_SPOT_ABOVE))
        report["soft_hairline"] = soft_hairline(skin, cover, Path(args.head_texture).resolve(), head_colour, eye_y, eye_z,
                                                bare, under_arch, nape_skin, middle_x)
        if not report["soft_hairline"]["texels_changed"]:
            head_colour = None
        print(f"[head_hair] soft hairline {json.dumps(report['soft_hairline'])}", flush=True)
        # The ears and the nape's arch take the tone of that texture where they join the head.
        t = time.time()
        sides = places(*np.nonzero(on_ear))[:, 0] < middle_x if on_ear.any() else np.zeros(0, dtype=bool)
        left_ear, right_ear = np.zeros_like(on_ear), np.zeros_like(on_ear)
        ear_r, ear_c = np.nonzero(on_ear)
        left_ear[ear_r[sides], ear_c[sides]] = True
        right_ear[ear_r[~sides], ear_c[~sides]] = True
        report["skin_tone"] = match_skin(colour, {"left_ear": left_ear, "right_ear": right_ear, "nape": on_nape,
                                                  "ear_cap": on_ear_cap},
                                         places, skin, head_colour or Path(args.head_texture).resolve())
        report["skin_tone"]["seconds"] = round(time.time() - t, 1)
        print(f"[head_hair] skin tone {json.dumps(report['skin_tone'])}", flush=True)

    top = slice(half, size)
    grown = {key: game_bake.grow(pixels[top], GROW) for key, pixels in
             (("colour", colour), ("normal", normal), ("roughness", rough), ("ao", ao))}
    # Every texel of the ears' corner takes the values of the nearest texel of an ear, so that no dark gap
    # between the ears' islands rims them at the smaller sizes the game draws at a distance.
    ear_rows = slice(0, int(math.ceil(EAR_SHARE * half)) + GROW)
    ear_cols = slice(int((1.0 - EAR_SHARE - EAR_GAP / 2) * size), size)
    if ear_faces:
        known = on_ear[top][ear_rows, ear_cols] & (colour[top][ear_rows, ear_cols, 3] > 0.5)
        for key, pixels in (("colour", colour), ("normal", normal), ("roughness", rough), ("ao", ao)):
            crop = pixels[top][ear_rows, ear_cols].copy()
            crop[..., 3] = known
            grown[key][ear_rows, ear_cols] = game_bake.grow(crop, max(crop.shape[:2]))
    metal_top = metal[top]
    sheet = {"colour": np.zeros((size, size, 4), dtype=np.float32), "normal": np.zeros((size, size, 4), dtype=np.float32),
             "rm": np.zeros((size, size, 4), dtype=np.float32)}
    sheet["colour"][top, :, :3] = np.where(grown["colour"][..., 3:4] > 0.5, grown["colour"][..., :3], UNBAKED_HAIR)
    sheet["colour"][top, :, 3] = 1.0
    sheet["normal"][top, :, :3] = np.where(grown["normal"][..., 3:4] > 0.5, grown["normal"][..., :3], (0.5, 0.5, 1.0))
    sheet["normal"][top, :, 3] = 1.0
    sheet["rm"][top, :, 0] = np.where(metal_top > 0.5, METAL_ROUGHNESS, grown["roughness"][..., 0])
    sheet["rm"][top, :, 1] = metal_top
    cavity = np.where(grown["ao"][..., 3] > 0.5, grown["ao"][..., 0], 1.0)
    sheet["rm"][top, :, 2] = 1.0 - CAVITY_KEEP * (1.0 - np.maximum(cavity, CAVITY_FLOOR))
    sheet["rm"][top, :, 3] = 1.0
    for key in sheet:
        sheet[key][:half] = strands[key]
    # The hair is made darker, but not the gold or the ears.
    kept = grown_mask((metal_top > 0.5) | on_skin[top], GROW)
    if ear_faces:
        kept[ear_rows, ear_cols] = True
    hair_top = sheet["colour"][top]
    middle = float(np.median(hair_top[~kept, :3] @ LUMA))
    hair_top[~kept, :3] = darker(hair_top[~kept, :3], middle)
    sheet["colour"][:half, :, :3] = darker(sheet["colour"][:half, :, :3], middle)
    report["darkened"] = {"factor": HAIR_DARKEN, "contrast": HAIR_CONTRAST, "grey": HAIR_GREY,
                          "middle_luma": round(middle, 3), "top_texels": int((~kept).sum())}
    sheet["rm"][:half, :, 3] = 1.0
    sheet["normal"][:half, :, 3] = 1.0
    game_bake.write_png(out / f"{TEXTURE}.png", sheet["colour"], True)
    game_bake.write_png(out / f"{TEXTURE}_n.png", sheet["normal"], False)
    game_bake.write_png(out / f"{TEXTURE}_rm.png", sheet["rm"], False)
    for image in images.values():
        bpy.data.images.remove(image)

    # The new HAIR: the shell and the gold, then the cards, in HAIR's own space.
    hair_obj = bpy.data.objects[HAIR]
    solid_co = world_vertices(solid)
    solid_faces = [tuple(poly.vertices) for poly in solid.data.polygons]
    solid_uv = [[tuple(uv[li]) for li in poly.loop_indices] for poly in solid.data.polygons]
    solid_free = [0.0 if cap_vertex[i] else sway.freedom(p) for i, p in enumerate(solid_co)]
    offset = len(solid_co)
    all_co = np.concatenate([solid_co, np.array([tuple(v) for v in card_verts])])
    # Join each hanging card to its tail or lock: its first swaying vertex moves onto the nearest swaying
    # vertex of the shell, so that kjk's strand solver finds one piece.
    free_shell = np.array([i for i, f in enumerate(solid_free) if f > SWAY_FREE])
    joined = 0
    if len(free_shell):
        kd = KDTree(len(free_shell))
        for k, i in enumerate(free_shell):
            kd.insert(solid_co[i], k)
        kd.balance()
        for j in joins:
            _, k, dist = kd.find(all_co[offset + j])
            if dist is not None and dist < 0.01:
                all_co[offset + j] = solid_co[free_shell[k]]
                joined += 1
    report["cards"]["joined_to_shell"] = joined
    # The arch at the nape, on the shell and the cards but not on the cap.
    if report["nape"].get("edge_z") is not None:
        liftable = np.zeros(len(all_co), dtype=bool)
        liftable[:shell_verts] = True
        liftable[offset:] = True
        report["nape"] |= nape_lift(all_co, liftable, head_surface, middle_x, float(centre.y),
                                    report["nape"]["edge_z"], centre, sway.rings)
        print(f"[head_hair] nape {json.dumps(report['nape'])}", flush=True)
    tip_movable = np.zeros(len(all_co), dtype=bool)
    tip_movable[:shell_verts] = True
    tip_movable[offset:] = True
    report["tail_tips"] = merge_tips(all_co, tip_movable, sway.rings)
    print(f"[head_hair] tail tips {json.dumps(report['tail_tips'])}", flush=True)
    # The tails stay inside the gold rings. The gold, the cap and the ears do not move.
    movable = np.ones(len(all_co), dtype=bool)
    movable[shell_verts:offset] = False
    card_point = np.zeros(len(all_co), dtype=bool)
    card_point[offset:] = True
    report["cuffs"] = inside_cuffs(all_co, movable, sway, card_point)
    print(f"[head_hair] cuffs {json.dumps(report['cuffs'])}", flush=True)
    faces = solid_faces + [tuple(offset + v for v in face) for face in card_faces]
    corner_uv = solid_uv + card_uv
    # The back faces: on the shell, the cap and the gold, and on every card face that sways.
    t = time.time()
    swaying_cards = [len(solid_faces) + i for i, face in enumerate(card_faces)
                     if max(card_free[v] for v in face) > SWAY_FREE]
    # The locks' sway fades in smoothly. The cap and the ears stay held.
    held = np.zeros(len(all_co), dtype=bool)
    held[:offset] = cap_vertex
    free, report["sway_locks"] = smooth_locks(all_co, solid_free + card_free, held, sway)
    print(f"[head_hair] sway locks {json.dumps(report['sway_locks'])}", flush=True)
    # The ears are closed surfaces of the head, so they need no back faces.
    solid_picked = [f for f in range(len(solid_faces)) if not ear_flag[f]]
    picked = solid_picked + swaying_cards
    all_co, copied = with_backs(all_co, faces, corner_uv, free, picked)
    report["back_faces"] = {"solid_faces": len(solid_picked), "card_faces": len(swaying_cards),
                            "vertices_copied": copied, "seconds": round(time.time() - t, 1)}
    print(f"[head_hair] back faces {json.dumps(report['back_faces'])}", flush=True)
    inverse = np.array(hair_obj.matrix_world.inverted())
    local = all_co @ inverse[:3, :3].T + inverse[:3, 3]
    mesh = bpy.data.meshes.new(HAIR)
    mesh.from_pydata(local.tolist(), [], faces)
    layer = mesh.uv_layers.new(name="UVMap")
    flat = [c for face in corner_uv for c in face]
    layer.data.foreach_set("uv", np.array(flat, dtype=np.float32).ravel())
    for poly in mesh.polygons:
        poly.use_smooth = True
    mesh.validate()
    old = hair_obj.data
    for m in old.materials:
        mesh.materials.append(m)
    hair_obj.data = mesh
    bpy.data.meshes.remove(old)
    for group in list(hair_obj.vertex_groups):
        hair_obj.vertex_groups.remove(group)
    group = hair_obj.vertex_groups.new(name="constraints")
    weights = np.array([weight_of(f) for f in free])
    for w in np.unique(weights):
        group.add([int(i) for i in np.nonzero(weights == w)[0]], float(w), "REPLACE")
    hair_obj.kb.constraints = "constraints"
    hair_obj.kb.bitmap = TEXTURE
    hair_obj.kb.displacement = DISPLACEMENT
    hair_obj.kb.period = PERIOD
    hair_obj.kb.tightness = TIGHTNESS
    swaying = all_co[weights > 0] if len(all_co) == len(weights) else np.zeros((0, 3))
    report["hair"] = {"vertices": len(mesh.vertices), "triangles": sum(len(p.vertices) - 2 for p in mesh.polygons),
                      "held_vertices": int((weights == 0).sum()), "swaying_vertices": int((weights > 0).sum()),
                      "swaying_shell_vertices": int(sum(weight_of(f) > 0 for f in free[:offset])),
                      "swaying_box_mm": [(swaying.min(0) * 1000).round(1).tolist(), (swaying.max(0) * 1000).round(1).tolist()]
                      if len(swaying) else None}
    print(f"[head_hair] hair {json.dumps(report['hair'])}", flush=True)
    report["nape"]["normals"] = nape_normals(skin, hair_obj, report["face_ranges"]["cap"], middle_x, float(centre.y))
    print(f"[head_hair] nape normals {json.dumps(report['nape']['normals'])}", flush=True)

    # hairbangs becomes an empty node, because the new HAIR holds all of her hair.
    bangs = bpy.data.objects.get(BANGS)
    if bangs is not None and bangs.type == "MESH":
        parent, inverse_parent, basis = bangs.parent, bangs.matrix_parent_inverse.copy(), bangs.matrix_basis.copy()
        collections = list(bangs.users_collection)
        bpy.data.objects.remove(bangs, do_unlink=True)
        empty = bpy.data.objects.new(BANGS, None)
        for c in collections:
            c.objects.link(empty)
        empty.parent = parent
        empty.matrix_parent_inverse = inverse_parent
        # KotorBlender exports only nodes that turn by quaternions.
        empty.rotation_mode = "QUATERNION"
        empty.matrix_basis = basis
        report["hairbangs"] = "now an empty node"

    # Pictures of the head with its new hair.
    if args.head_texture:
        head_png = Path(args.head_texture).resolve()
        head_mat = preview_material("head-preview", head_colour or head_png, head_png.with_name(head_png.stem + "_n.png"),
                                    False)
        hair_mat = preview_material("hair-preview", out / f"{TEXTURE}.png", out / f"{TEXTURE}_n.png", True)
        drawn = [o for o in bpy.data.objects if o.type == "MESH" and o.name in head_names and o.kb.render]
        saved = {}
        for obj in drawn:
            saved[obj.name] = list(obj.data.materials)
            obj.data.materials.clear()
            obj.data.materials.append(hair_mat if obj is hair_obj else head_mat)
        shown = np.concatenate([world_vertices(o) for o in drawn])
        shown = shown[shown[:, 2] > eye_z - 0.12]
        view_centre = Vector((0.0, float(shown[:, 1].min() + shown[:, 1].max()) / 2, float(eye_z + 0.02)))
        report["pictures"] = render_views(out, args.name, view_centre, drawn)
        for obj in drawn:
            obj.data.materials.clear()
            for m in saved[obj.name]:
                obj.data.materials.append(m)

    # Free the head again and save it.
    for obj in (solid, hair_src, gold_src, face_src):
        bpy.data.objects.remove(obj, do_unlink=True)
    root.parent = None
    root.matrix_basis = Matrix.Identity(4)
    for obj in body_objects:
        if obj.name not in head_names:
            bpy.data.objects.remove(obj, do_unlink=True)
    blend = out / f"{args.name}-head-hair.blend"
    bpy.ops.wm.save_as_mainfile(filepath=str(blend), compress=True)
    report["blend"] = str(blend)
    report["seconds"] = round(time.time() - started, 1)
    (out / f"{args.name}-hair.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(f"[head_hair] done in {report['seconds']} s", flush=True)


if __name__ == "__main__":
    main()
