# Layout files and design tokens

kjk draws its screens from layouts. A layout is either one of KOTOR's `.gui` files, kjk's change to one, or a layout of kjk's own. This page describes kjk's own layout files and the design tokens they name. The components that a layout file places are on their own page, `docs/UI-COMPONENTS.md`.

## Design tokens

**Design tokens** (`data/ui/tokens.json`, the W3C Design Tokens format
2025.10). They hold the screens' palettes and the UI catalogue's own
colours in the game: those of its bar and notices, its device frame, its
stripes backdrop and its outline view. The ui crate's build script writes
the palettes and those colours from this file, so it is their only source. They also hold KOTOR's bitmap fonts by their use (`com.kjk.bitmapFont` holds
the texture), and the smallest body heights of `docs/UI-GUIDELINES.md`.
`kjk gui census` counts what the layouts of each install use into
`data/ui/census.json`: the layouts, the controls of each kind, and the
controls that use each font, text colour and border texture. It is the
"before" the tokens are measured against.

### kjk's own types of token

The W3C format has no type for KOTOR's bitmap fonts, textures, nine-slice
borders or sounds, so kjk writes each as an extension of its own. A token
of these types names a KOTOR resource by its name, and its `$value` is
that name.

- A bitmap font is a token of the group `font`, of the W3C type
  `fontFamily`. Its extension `com.kjk.bitmapFont` holds the font's
  `texture`, and may give a text `size` ("Colours and fonts" below).
- A texture is a token of the group `texture`. Its extension
  `com.kjk.texture` holds the texture's name as `texture`. The minus and
  plus arrows of a stepped option's row are `texture.arrow-minus` and
  `texture.arrow-plus`.
- A nine-slice border is a token of the group `border`. Its extension
  `com.kjk.nineSlice` holds the texture of its corners as `corner`, the
  texture of its edges as `edge`, and how wide their art is as `width`, a
  whole number of layout pixels from 1 to 256. The token's `$value` is
  the edges' texture. KOTOR II's rounded rim is `border.rim`. The console,
  the arena's panel and the action bar's grid of items draw it.
- A sound is a token of the group `sound`. Its extension `com.kjk.sound`
  holds the sound's name as `sound`. The journal's two sounds and the
  seven sounds of pazaak are tokens of this group.

A resource name is 1 to 16 lower case letters, digits and `_`. The tokens
of the last three types are checked each time the tokens are read
(`ui::token_types`). A token that lacks a field of its type, gives a name
that is not a resource name, gives a width out of range, or has a `$value`
other than its name is an error that names the token. The ui crate's build
script checks them the same way, and writes a constant for each token in
`ui::tokens`, so that `texture.arrow-minus` is
`ui::tokens::texture::ARROW_MINUS`. A token of these types is added only
where it replaces a name that the code would otherwise write itself.

## Layout files

**Layout files** (`ui::layout_files`, `data/ui/layouts`). kjk has layouts
of its own, written as TOML text by hand. A file is one of two kinds. An
override changes a KOTOR layout. A standalone layout builds a whole screen
with no KOTOR layout under it. Both are read into the same `Gui` that a
`.gui` is read into, so `ui::paint`, the stack, the headless renders, the
GPU path, the control trees and the catalogue draw them without any special
case.

### What a file holds

A file names KOTOR's resources by name only: its
textures, its fonts and the parts it copies. It never holds game art or
the game's text. A control's words are either kjk's own (`text = "OK"`)
or the number of a talk table line (`strref = 1582`), never both.

### An override

**An override** is the file `data/ui/layouts/NAME.toml`, where NAME is
the KOTOR layout it changes, as a screen names it (`optionsmain`, not
`optionsmain_p`). Its first line is `override = "NAME"`. The override is
applied right after the `.gui` is read, before the screen's own `shape`.
A `[[control]]` table whose `tag` is in the layout changes that control.
A table with a tag that is not in the layout adds a control, and it needs
a `kind` or a `part`. A table with `remove = true` takes the control
away, together with the focus links that led to it. A control that is
not named stays as KOTOR has it. This is the example in the repository:
it moves the Back button of the options screen to the right end of its
bottom line, and draws the title in the base colour of the text.

```toml
# An override of KOTOR's optionsmain layout, the main options screen. The
# Back button moves to the right end of the bottom line, and the title is
# drawn in the base colour of the text. docs/UI-LAYOUTS.md, "Layout files", describes the
# format.
override = "optionsmain"

[[control]]
tag = "BTN_BACK"
left = 605
top = 516

[[control]]
tag = "LBL_TITLE"
text_color = "color.tsl-layout.base"
```

### A standalone layout

**A standalone layout** is the file `data/ui/layouts/NAME.toml` with
`layout = "NAME"` and, usually, `frame = [800, 600]` (the frame of
KOTOR II's full-screen layouts, which it has when `frame` is left out). A
screen names it with the prefix `kjk:`, so `fn layout(&self) -> &str`
returns `"kjk:layout_test"`. Its controls are all in the file, each in
a `[[control]]` table. The `[root]` table gives the frame the screen is
drawn in: `like = "optionsmain"` takes the border and the colour of that
KOTOR layout's root, and `border` and `color` set them directly. A
standalone layout is read from KOTOR II's art and layouts, like every
screen is. On a KOTOR campaign the stack recolours it to KOTOR's blue
as it does for any screen, so one file serves both skins. The screen
module needs a story file in `data/ui/stories`, as every module does. This
is the test screen of the repository, `layout_test`, which has a title,
a list box, two sliders, a check box and two buttons:

```toml
# A kjk screen with no KOTOR layout under it, built from KOTOR's parts. The
# screen crates/ui/src/screens/layout_test.rs names it as "kjk:layout_test".
# docs/UI-LAYOUTS.md, "Layout files", describes the format.
layout = "layout_test"
frame = [800, 600]

# The root takes KOTOR II's options frame: its border and colour.
[root]
like = "optionsmain"

[[control]]
tag = "LBL_TITLE"
part = "optionsmain:LBL_TITLE"
text = "Layout test"

[[control]]
tag = "LBL_BAR1"
part = "optionsmain:LBL_BAR1"

[[control]]
tag = "LBL_BAR2"
part = "optionsmain:LBL_BAR2"

[[control]]
tag = "LBL_BAR3"
part = "optionsmain:LBL_BAR3"

# The list box, with its rows and its scroll bar, is the save list's.
[[control]]
tag = "LB_ITEMS"
part = "saveload:LB_GAMES"
left = 78
top = 134
width = 340
height = 364
move_to = { right = "SLI_FIRST", down = "BTN_BACK" }

[[control]]
tag = "LBL_FIRST"
part = "optsound:LBL_MUSIC"
left = 440
top = 138
text = "First slider"

[[control]]
tag = "SLI_FIRST"
part = "optsound:SLI_MUSIC"
left = 440
top = 162
move_to = { up = "none", down = "SLI_SECOND", left = "LB_ITEMS" }

[[control]]
tag = "LBL_SECOND"
part = "optsound:LBL_MUSIC"
left = 440
top = 214
text = "Second slider"

[[control]]
tag = "SLI_SECOND"
part = "optsound:SLI_MUSIC"
left = 440
top = 238
move_to = { up = "SLI_FIRST", down = "CB_OPTION", left = "LB_ITEMS" }

[[control]]
tag = "CB_OPTION"
part = "optgameplay:CB_AUTOSAVE"
left = 440
top = 300
text = "A check box"
move_to = { up = "SLI_SECOND", down = "BTN_OK", left = "LB_ITEMS" }

[[control]]
tag = "BTN_BACK"
part = "optionsmain:BTN_BACK"
left = 75
top = 516
move_to = { up = "LB_ITEMS", right = "BTN_OK" }

[[control]]
tag = "BTN_OK"
part = "optionsmain:BTN_BACK"
left = 205
top = 516
text = "OK"
move_to = { up = "CB_OPTION", left = "BTN_BACK" }
```

### The fields of a control

Each field is an entry of `layout_files::FIELDS`, which gives its name and
how it reads. A new field is an entry there, a field of
`layout_files::Spec`, and what it changes in the control
(`layout_files::change`). It is also named in the list below. The probe
`layout_fields_documented` fails when a field of the table is not.

- `tag` names the control. Two controls of one file never share a tag.
  Tags are compared without regard to case.
- `kind` is one of `panel`, `label`, `button`, `check_box`, `slider`,
  `scroll_bar`, `progress` and `list_box`.
- `part = "LAYOUT:TAG"` starts the control as a copy of that control of
  a KOTOR layout, with its borders, its font, its rows and its scroll
  bar. LAYOUT is a name as screens give it (`optsound`), and KOTOR II's
  `optsound_p` is read in its place. The fields in the file are applied
  to the copy. `kjk gui layout-text GAME LAYOUT` writes a KOTOR layout
  out as the text of a layout file, to see what a part holds. It leaves
  the game's words out and keeps the numbers of the talk table lines. A
  player's kjk does not have this command. There, `kjk show tsl
  equip_p.gui` prints the layout `equip` with the tag, the place, the
  colours and the pictures of each control. The file of a KOTOR II layout
  has the name of the layout with `_p` behind it.
- `parent = "TAG"` puts a new control inside another, so it is drawn
  with it. Without it a new control is on the layout's root.
- `left`, `top`, `width` and `height` are in layout pixels, counted from
  the root's top left, as in KOTOR's own layouts. Nothing else anchors a
  control. The stack scales the whole layout to the window as it scales a
  KOTOR layout, so a file looks the same at the five sizes of the
  catalogue. A control that moves with `left` or `top` takes the controls
  inside it along, such as a list box's rows and its scroll bar. A
  change of `width` or `height` resizes a list box's row and its scroll
  bar with it. The row keeps the room it left at the box's right, and
  the scroll bar stays as far from the box's edge and becomes as much
  taller or shorter as the box. A copy of KOTOR's description box made
  56 pixels tall therefore has a scroll bar 56 pixels tall, and not
  KOTOR's 364.
- `text` and `strref` give the words. `text = ""` clears the words of
  a copied control, so a button copied from `optionsmain:BTN_GAMEPLAY`
  no longer says "Gameplay". `font` is a font token (`font.body` from
  `data/ui/tokens.json`) or the name of KOTOR's font resource
  (`dialogfont16x16`). KOTOR's dialog fonts (`font.body`, `font.small`
  and `font.large`) have small capitals in place of lower case letters,
  so a label in them shows "Head height" as small capitals. Words that
  need ordinary upper and lower case letters, such as a description,
  use `font.sentences`. `align` is some of `left`, `centre`, `right`,
  `top`, `middle` and `bottom`, as `"centre middle"`. A copied label
  keeps its part's alignment, which is most often centred, so a row's
  label usually needs `align = "left middle"`. `text_color` is the
  colour of the words.
- `text_size` draws the control's words larger or smaller than its font's
  own size. It is a share of that size, from 0.5 to 4, so
  `text_size = 1.5` draws the words half as large again. One font can
  then give a heading, a body and a caption. The size is rounded so that
  a line of words is a whole number of the display's pixels, which keeps
  the edges of the letters sharp. Above its own size a font is read from
  its large sheet, the "b" sheet, where the small sheet would be read. A
  font token can carry a size as well ("Colours and fonts" below).
- `pulse = false` stops a focused control's words from pulsing, and
  `pulse = true` makes them pulse. Without it KOTOR's rule applies. Under
  that rule a focused control's words pulse unless the control has
  highlight art or is drawn by a component, which show the focus
  steadily.
- `lit_by` names the controls whose focus lights this control, as one tag
  or a list of tags. A row's frame with `lit_by = ["SLI_ROW#", "BTN_ROW#"]`
  is drawn focused while its slider or its button has the focus. It is
  the way to light a frame, a band or an icon that is a control of its
  own. `lit_as = "chosen"` draws the control chosen (`selected`) in place
  of focused. Every tag is checked when the layout is built.
- `hint` gives an edit box words that show while it holds none, such as
  "Search all sliders". They are drawn where the typed words start, after
  the room of the caret and a space, so that the caret blinks before them. They are
  in the disabled colour, or in `hint_color` where it is given.
- `prompt` shows a pad's button while the player plays with a pad, such as
  `prompt = "LeftTrigger"` for the left bumper beside a row of tabs. The
  button is drawn as the pad in use draws it, the Xbox, PlayStation,
  Nintendo or Steam Deck pad, as the hint bar draws its buttons. The
  control is hidden while the player uses the mouse and the keyboard. A
  button is named as the settings name it, such as `South`, `LeftTrigger`
  or `LB+North`. A name that is not a button is refused.
- `border`, `hilight`, `selected` and `hilight_selected` are the four
  frames of a control: at rest, focused, chosen, and both. Each is a
  table of `corner`, `edge` and `fill` (texture names), `fill_style`,
  `dimension`, `inner_offset`, `inner_offset_y`, `color` and `pulsing`. A field that is
  given replaces the one of the frame being changed. `frames` is the
  same table, and it changes each of the four frames that the control
  has, under the fields that a frame's own table gives. It adds no
  frame. `frames = { dimension = 6 }` makes all the borders of a small
  icon button thin, so that its picture is not drawn inside wide
  corners.
- `component = "NAME"` draws the control as one of kjk's components,
  and `options` sets it up, as `options = { color = "#c8a070" }`. The
  components and their options are listed in `docs/UI-COMPONENTS.md`.
- `move_to = { up = "TAG", down = "TAG", left = "TAG", right = "TAG" }`
  sets where the pad and the arrow keys move the focus from this
  control. A direction left out keeps what the control had. `"none"`
  says that there is no control that way. Every tag is checked.
- `looping` and `padding` set the same fields of a list box as KOTOR's.
  `row_height` sets the height of a list box's row, and
  `left_scrollbar = true` puts its scroll bar on the left.
- `color` and `alpha` set the control's own colour and opacity, as
  KOTOR's `COLOR` and `ALPHA` do. `alpha` is a number from 0 to 1.
- `thumb` names the picture of a slider's or scroll bar's thumb.
  `progress` is a frame table, like `border`, for a progress bar's fill.
  `start_from_left = false` fills a progress bar from the bottom.
  `value = [3, 10]` gives a progress bar or a scroll bar its current
  value and its largest.
- `remove = true` takes the control out (an override only).
- `bind_text`, `bind_progress`, `bind_visible`, and `bind_color` bind the
  control to keys on the runtime UI data bus (`core.*` or
  `mod:<mod_id>:<key>`). `bind_text` formats the key's value as the control's
  words, `bind_progress` sets a progress bar's fill share (`0` to `1`),
  `bind_visible` shows the control only when the key is truthy (prefix
  with `!` to invert), and `bind_color` tints the control with an RGB
  colour value from the bus. Mod IDs are compared lowercased and may contain
  dots (`.`), underscores (`_`), and hyphens (`-`).
- `bind_strref` binds the control's words to a string of the game's own
  `dialog.tlk`. The key's value is the string's number, such as `48208` for
  K1's "COMBAT MODE engaged" message. The player's install supplies the
  words, so a mod can show the game's text without copying it. A value that
  is not a whole number above 0 leaves the control's words as they are. When
  a control has both bindings, `bind_strref` wins while its value names a
  string.
- `on_press = "<sim_mod_id>:<input_id>"` binds a button to a declared
  `action` input of a simulation mod (`[inputs.<input_id>]` in that mod's
  `mod.toml`). Pressing the button on a stack screen or clicking it on a
  HUD layout with the free cursor resolves that mod's assigned index,
  action tag, and pause rule and sends `Action::Mod` with an empty
  payload. Undeclared inputs are ignored with a warning.
- `on_press = "@screen:press"` and `on_press = "@screen:press:<number>"`
  work in the screens of mods (`docs/modding-sdk/screens.md`). The mod
  hears which control the player pressed, with the number or with 0.
  `on_press = "@screen:close"` closes the screen.
- `bind_icon` and `bind_pos` bind a control to icon and screen-position keys
  on the runtime UI data bus (`mod:<mod_id>:<key>`). `bind_icon` sets the
  control's icon texture from an `Icon` value, and `bind_pos` moves and
  shows or hides the control from a `Vec2` value (`x`, `y`, `visible`).
- `bind_size` sets a control's width and height, in the layout's pixels,
  from a bus key. A `Float` or `Int` value sets both to the same number. A
  `Vec2` value sets the width to `x` and the height to `y`. The control
  keeps its middle where it was, so a control with both `bind_size` and
  `bind_pos` stays centred on its position. A value that is not a positive
  number leaves the control's size as the layout gives it. The Classic
  mode's reticles use it to shrink with distance, as KOTOR's do.
- `bind_edge` keeps a `bind_pos` control inside the HUD's arrow area
  (`LBL_ARROW_MARGIN`), as KOTOR keeps its target reticle. Its value is
  a bus key whose `Icon` value is an arrow texture that points left. While
  the position is at least 32 layout pixels inside every side of the area,
  the control is centred on it as usual. Otherwise the HUD draws the arrow,
  32 pixels square, at the area's nearest side, turned to point outwards.
  When the key has no texture, the control hides there instead.
- `bind_behind` names a bus key whose truth says that the `bind_pos`
  position is the mirror image of a point behind the camera. A control
  with `bind_edge` then always shows its arrow at the area's left or right
  side, as KOTOR does for a target behind the player.
- `unhide = true` restores a native HUD control that the stock HUD hides
  when a mod layer overrides it. `when_mode_active = true` (or a mod ID)
  gates an added control to render and receive clicks only while the
  matching switchable sim mode is active in `Snapshot::active_sim_modes`; on
  an existing base control, its overlay bindings, `unhide`, and events apply
  only while that mode is active, leaving the base control's own visibility
  intact when the mode is off.
- `on_right_click`, `on_wheel_up`, and `on_wheel_down` bind right-clicks and
  scroll-wheel ticks over the control to declared mod input IDs
  (`<mod_id>:<input_id>`), delivering them to the view mod's UI event queue
  and declared action path.
- These fields of KOTOR's `.gui` cannot be set by a layout file yet. A
  copied part keeps them as KOTOR has them. They are the frames and the
  font of a list box's row (`PROTOITEM`), apart from its height. They
  are also the frames of a list box's scroll bar (`SCROLLBAR`) and its
  arrows (`DIR`), the way a thumb is drawn, flipped, turned and aligned
  (`DRAWSTYLE`, `FLIPSTYLE`, `ROTATE` and `ALIGNMENT` of `THUMB`), and
  the pulsing of words (`TEXT`'s `PULSING`), which `pulse` covers. kjk reads `DRAWMODE`,
  `VISIBLEVALUE`, `Obj_Locked` and `Obj_Parent` and does not use them,
  so a layout file has no need of them.

### A layout docked to the window's edge

A standalone layout with `dock = "left"` at its top, next to `frame`, is
drawn against the window's left edge instead of in its middle. It is as
tall as the window and keeps its frame's shape, so on a wide window the
world shows to its right. The graphics menu's datapad
(`data/ui/layouts/graphics_datapad.toml`) is such a layout. While a
docked screen is open, or is under a popup that is open, the stack draws
none of the screens under it and no veil, and it does not count as
covering the world. The game then draws the world beside it
(`Stack::docked_width`).

An override cannot set `dock`. A layout that kjk
ships inside the game, and not only in the checkout, is listed in
`layout_files::BUILT_IN`.

The datapad's menu keeps one grid inside the datapad's screen, its glass.
The header, the row of tabs, the rows' box, the description's box and the
row of buttons all have the same left edge and the same right edge. The
blocks are as far from the glass on the left as on the right, and as far
at the top as at the bottom. They are 8 layout pixels apart. The title,
the rows' names and the description's words all start 12 layout pixels
inside their block. The screen keeps the grid when it lays the layout out
again for the size its words are drawn at. The rows' box keeps as much
room under its last row as above its first, and the description's box
takes the height that the rows' box gives up. The description's words
give up the room of its scroll bar only while they scroll. The tabs fill
their row, and each is as wide as its name with the same room on each
side. The four buttons are equally wide. A button whose words need more
room is as wide as they need, and the other buttons share what is left
equally. The probe `graphics_datapad_grid` checks the grid at three window
sizes and two text sizes.

### Repeated controls

A `[[repeat]]` table writes a row or a group of
controls once, and the file is read as if each copy had been written
out in its place. The control trees, the focus links, the catalogue and
the screen's Rust see the copies as ordinary controls.
- `count` is the number of copies. Each control of the group is a
  `[[repeat.control]]` table under the `[[repeat]]` table, with the
  fields of any control.
- A repeated control's tag has a `#`, which each copy writes as its
  number from 0. `tag = "LBL_ROW#"` with `count = 10` gives `LBL_ROW0`
  to `LBL_ROW9`. A `#` in `parent` and in the tags of `move_to` is the
  copy's number too, so `move_to = { left = "LBL_ROW#" }` links each
  copy to the label of its own row.
- `step = [x, y]` moves each copy that many layout pixels from the one
  before it, so `step = [0, 22]` puts the rows 22 pixels apart. A
  control that the step moves writes its `left` or `top`, and the step
  is added to it.
- `columns = N` lays the copies out in a grid of N columns, left to
  right and then down. The step's x is then the distance between two
  columns, and its y the distance between two lines.
- `text` and `strref` may be a list with one value for each copy, as
  `text = ["Head", "Forehead", "Eyebrows"]`. Any other field has the
  same value in every copy.
- The copies take their place in the file's order, where the
  `[[repeat]]` table is written. Copy 0's controls come first, then copy
  1's, and so on.
- A screen names a repeated control with `layout_files::Numbered`, as
  the file names it: `const SLIDERS: Numbered = Numbered::new("SLI_ROW#",
  10)`. `SLIDERS.tag(3)` is `"SLI_ROW3"`, `SLIDERS.copy("SLI_ROW3")` is
  `Some(3)`, and `SLIDERS.tags()` gives every tag in order.
  `layout_files::copy_of(tag, &[LABELS, SLIDERS])` says which row a tag
  is in and which of the row's controls it is. A screen never needs to
  list the tags one by one.

```toml
# Ten rows, 22 pixels apart. Each row has its words and a slider.
[[repeat]]
count = 10
step = [0, 22]

[[repeat.control]]
tag = "LBL_ROW#"
part = "optsound:LBL_MUSIC"
left = 440
top = 138
align = "left middle"

[[repeat.control]]
tag = "SLI_ROW#"
part = "optsound:SLI_MUSIC"
left = 600
top = 138
```

### Colours and fonts

A colour is written as a token of
`data/ui/tokens.json` (`color.tsl-layout.base`), as a hex colour
(`"#1ab28c"`), or as three numbers from 0 to 1 (`[0.1, 0.7, 0.55]`). The
tokens of KOTOR II's layouts (`color.tsl-layout.*`) are recoloured for a
KOTOR campaign with the rest of its art. The file `tokens.json` is
read each time a layout file is read, so a change to it shows at once.

A font is written as a font token (`font.body`) or as the name of KOTOR's
font resource (`fnt_d16x16`). A font token may also give a text size, as
`size` in its `com.kjk.bitmapFont` extension. A control that names the
token then draws at that size unless it gives its own `text_size`. A
heading token can so be KOTOR's `fnt_d16x16` at 1.5 times its size.

`kjk gui fonts [GAME]` lists every font sheet of each install. For each
sheet it gives the height of its glyphs, which is their height in pixels
on a 1080p screen, how many glyphs it has, the font tokens and the number
of KOTOR's controls that use it, and whether it draws. When a layout file
is built, every font it names and every font token is checked. A font
that draws nothing, because it does not exist, has no glyph table, has
glyphs with no size or has a clear sheet, is an error that names the
control or the token and the cause.

### Errors

A file that cannot be read never panics and never draws
half a screen. The error names the file, the control and the cause, and
lists the choices: the fields of a control, the tags of the layout, the
names of the tokens. An override that fails closes the screen it was
meant for, and the log and the catalogue say why. The catalogue keeps the
screen it had when a reload fails.

### The switch

The setting `ui.layout_overrides` (`true` or `false`)
turns the overrides on and off. In the game it is off unless it is set,
so KOTOR's layouts are drawn. In the catalogue and in `kjk gui screen`
it is on unless it is set. The catalogue's key `F5`, or LB with the
D-pad's left button, switches between KOTOR's layout and the override
while a story is open. The status bar's `Layouts` line says what is
drawn: `KOTOR's`, `kjk's override of NAME`, `KOTOR's NAME, override off`
or `kjk's NAME` for a standalone layout. A notice says so as well when the
key is pressed. `ui catalogue overrides on|off|toggle` does the same from
the console, and a story step `set ui.layout_overrides false` turns them
off for a headless picture. Standalone layouts are drawn whatever the
setting says.

### Hot reload

The folder `data/ui/layouts` is one of the sources the
catalogue watches (`kjk_game::story_watch`). Saving a file there, adding one or
removing one stages the open story again, as a change to the story file
does.

### Where the files are read from

The folder is the one of the checkout
the program was built from, as the story files are, so a build that
runs away from its checkout has no overrides and no standalone layouts.
