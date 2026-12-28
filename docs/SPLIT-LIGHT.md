# The split light

A normal bake stores all the light of an area as one finished lightmap. A split bake stores it in parts. The game adds the parts up for the light that the area has now, and adds them up again when that light changes. A moving sun, a time of day and clouds all use this one system.

An area has a split bake when its folder `bakes/<module>` holds the folder `day` with a `day.toml`. `kjk detail-bake --day` writes both. Every other area loads and looks as it did before. No environment variable turns the system on or off.

## The parts

| Set | What it holds | How many |
|---|---|---|
| `suns` | The light that the suns of one moment send back from the surfaces | One for each baked place of the suns |
| `sky-high` | The light of the sky, for the part that is brightest straight up | One |
| `sky-low` | The light of the sky, for the part that is brightest at the horizon | One |
| `lamps` | The light of the area's lamps | One, or none when the lamps give nothing |

No set holds the direct light of the suns. The game draws that live.

`day.toml` names each set, its kind and the colours that it was made for:

```toml
[[set]]
name = "a12"
kind = "suns"
[[set.sun]]
toward = [-0.085, -0.980, 0.182]
colour = [1.215, 1.095, 0.922]

[[set]]
name = "sky-high"
kind = "sky-high"
colour = [0.589, 0.617, 0.671]
```

Each set is a folder of `day` with the files of a normal bake: the lightmaps (`.klm`), their directions (`.dir.png`), the light probes and the light of the placeables' vertices.

## How the parts are added up

- `sky_now::SkyNow` is the one owner of the suns, the sky's light, the lamps' share and the clouds. `SkyNow::baked_light` gives the light that the area has now.
- `split_light::Index::shares` says how much of each set makes that light. A set's light is multiplied by the colour now, divided by the colour that the set was made for.
- For the suns it takes the set made for the nearest place, and the nearest one on the other side of the sun. A sun that stands exactly in a baked place takes that set alone.
- `split_light::Sum` adds the lightmaps up as linear light. It knows nothing of how a set is stored.
- `viewer::BakeFolder` gives the sum to whatever reads a bake. A reader of a bake therefore never knows whether the bake is split.
- `game_render::split_light` watches the owner. When a set's share has changed by 1% or more, it adds the parts up again in the background, and puts the lightmaps, the light probes and the placeables' light in place together. The light so changes in small steps.

A test (`every_other_reader_takes_the_suns_from_their_owner`) fails when another file reads the parts, or the suns that an area was loaded with, by itself.

## The live sun

The suns' direct light comes from the ray-traced direct light, and only where the graphics card can trace rays. Without ray tracing the game takes the share of the sun that the bake stored for each place (the lightmap's alpha). That share is right for a baked place of the sun. A sun that moves without ray tracing gets a blend of two shadows and no moving shadow.

- **Rooms** take it in `odyssey.wesl`.
- **Placeables with stored light** take it there too, on top of the light of their vertices.
- **People and other models** take it from the light probes and the traced shadows of `odyssey.wesl`.
- **Plants** take it in `grass.wesl` (`ground_light`). They work with the light of the ground under them, so the sun is added to that light. The depth pass marks a plant's pixels in the alpha of the normal texture, so that the rays start at the plant.
- **Leaves** and other sheets with a see-through texture stop the sun with the outline of the texture (`leaf_outline.rs`). A ray cannot read a texture. The outline is as fine as the soft edge of a shadow needs, at least 4 cm a texel. A sheet with finer parts than that, such as a tuft of grass, throws no shadow.
- Meshes with a lightmap of a room without walkable ground stop the sun as well. The rooms of the sky never do.

## Clouds

`game_sky` calls `SkyNow::set_clouds` with the shares of the light that clouds let through: of the suns' bounced light, and of the sky's two parts, by colour. The shares follow the clouds over about 40 seconds and change in steps of 2%, because each step adds the lightmaps up again. The first shares of an area are taken at once.

A cloud's shadow on one place of the ground is not among them. The surfaces multiply the direct sun by it where they add that sun (`SKY.md`, "Clouds").

## Open

- The cost of the live sun on the graphics card is not measured.
- In the Courtyard the paving has a stronger sheen of the sky than under the old bake. The cause is not known.
- In the Courtyard some rocks at the river are darker than under the old bake. The cause is not known.
- Some joints between stones keep a thin lit edge.
- A river mirrors a picture of the sky, and that picture does not follow a moving sun.
- Graphics cards without ray tracing are not tested. A moving sun has no true moving shadows there.
- The bake leaves out most leaves of trees, so the bounced light and the light of the sky pass through them.
