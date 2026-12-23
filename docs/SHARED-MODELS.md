# Shared models

A shared model is one file that many rooms show. A remastered ship or house is made once, and each room says where it stands. A change to the file then reaches every room. The code is `crates/game/src/shared_model.rs` and `crates/game/src/replacement.rs`.

## The files of a mod

| File | What it is |
|---|---|
| `shared/<name>.glb` | The model. |
| `rooms/<room>.toml` | Where models stand in a room. It follows the rules of the room's own file, `rooms/<room>.glb`, and is read after it. |
| `rooms/<room>/<part>.toml` | The same as a part of the room. It follows the rules of `rooms/<room>/<part>.glb`. |
| `rooms/light/<light>.klm` and `<light>.dir.png` | The baked light picture of one placement (see below). |

For each file, the last mod in the load order that has one wins. The model and the room's file may come from two mods. A mod for both KOTOR games says `game = ["k1", "tsl"]` in its `mod.toml`.

## Placing a model

```toml
# rooms/m17ab_00c.toml
hide = [0, 1, 2]             # the room's own meshes that are not drawn

[[place]]
model = "ebon-hawk"          # shared/ebon-hawk.glb
at = [0.48, -5.10, 0.27]     # metres, in the room's own space
turn = -123.5                # degrees about the vertical axis, counterclockwise from above
light = "m17ab_00c_lm0"      # the light picture of this placement
```

| Key | What it does |
|---|---|
| `hide` | The numbers of the room's own meshes to leave out. `kjk export-room` gives each mesh's number as `kjk_index`. |
| `model` | The name of the shared file. |
| `at` | Where the model's origin stands, in metres in the room's own space. This is the space that `kjk export-room` writes. |
| `turn` | How far the model is turned, in degrees. 0 when it is left out. |
| `light` | The name of the light picture that the model's lit meshes show here. |
| `light_rect` | The placement's rectangle of its light picture: left, top, width and height, from 0 to 1. Several placements can then share one picture. The whole picture when it is left out. |
| `alpha` | How opaque meshes of the model are here, by their names, from 0 to 1, such as `{ glass = 0.6 }`. A mesh that is not named is opaque. |
| `solid` | At the top of the file. The same as `kjk_solid` in a `.glb`: the file is drawn without a bake too, without its new light pictures. |
| `unbaked` | At the top of the file. The same as `kjk_unbaked` in a `.glb`: the file is drawn only without a bake. |

A room can have any number of `[[place]]` tables. All of a file's placements together may hold at most 2,000,000 triangles.

## The model's file

- Its points are in the model's own space, in metres, with Z up.
- A mesh that takes baked light has a material named `texture|light`, and its second texture coordinates are its light layout. Each placement puts the name of its own light picture in place of the word after the bar. A mesh whose material is named `texture|` takes no light picture.
- Lighter versions for the distance are meshes with `kjk_lod`, as in a room's `.glb`. Every placement gets them.
- A mesh needs no `kjk_add` and no `template`. A shared model takes no settings from the room's own meshes. It hangs under the room's first node, so it never moves with an animation.
- A `kjk_index` is refused, because only a room's file can replace one of the room's meshes.

## The light picture

A name that no mesh of the original room has is a new light picture. `kjk detail-bake` bakes one for each such name, with the model standing in its place. As in every room file, a new light picture needs a bake: without one, the room's own file is left out and the room is drawn as KOTOR's. A placement that takes over a light picture of the original room, as in the example above, is drawn under plain Enhanced lighting as well.

The bake's folder (`bakes/<module>/`) counts whole, from the last mod that has one. A mod that adds a model to an area whose bake belongs to another mod therefore holds its own light pictures in `rooms/light/`. Under any bake of the area, a picture there comes before the bake's picture of the same name.

## When a file is missing or changes

If a shared file is missing or does not read, the whole room file is left out, its `hide` list too. The room's original meshes are then drawn, and the log says which file is missing. A key that kjk does not know has the same effect.

The shared files, the room files and the light pictures are watched together with the room replacements. When one of them is saved while an area is open in kjk Studio, the area is drawn again.

## Limits

- A placement cannot change the model's size, and it turns only about the vertical axis.
- Each placement has its own copy of the points in graphics memory. kjk merges the still meshes of a room by their material and keeps their points in the room's space. Textures are shared.
- A shared model is drawn only. What the player walks on and bumps into comes from the area's own files (`areas/<module>.toml`).
