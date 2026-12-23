# The template `music`

The template `music` makes a mod that replaces the music of the main menu.

## The files

| File | What it does |
| --- | --- |
| `streammusic/mus_theme_cult.wav` | The music of the main menu of KOTOR. |
| `streammusic/mus_sion.wav` | The music of the main menu of KOTOR II. A mod has only the file of its own game. |

A file in `streammusic` replaces the game's track with the same name. The track of the template is a short tune that kjk made, so everybody may use it.

## What to change first

1. Put your own music into `streammusic` under the same name. The file can be a WAV file or an MP3 file whose name ends in `.wav`, because the game's own tracks are MP3 files with that ending. A track repeats when it ends.
2. Replace other tracks. The music of an area is a row of `ambientmusic.2da`. The column `resource` has the name of the track.
   - Some tracks of KOTOR are `mus_area_tarisup`, `mus_area_enclave`, `mus_bat_enclave` and `mus_theme_carth`.
   - Some tracks of KOTOR II are `mus_a_100` for Peragus, `mus_a_200` for Telos and `mus_a_300` for Nar Shaddaa.
3. A sound effect goes into `streamsounds`, and a spoken line goes into `streamwaves` or `streamvoice`.

Music that somebody else made belongs to its maker. Leave `redistributable = false` in `mod.toml` unless its maker allows you to share it.

## See the result

`kjk mod try . --window` opens the game, so that you can hear the music. `kjk mod check .` finds a file that the game cannot play.
