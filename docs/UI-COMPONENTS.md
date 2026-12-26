# Components

A component is a kind of control that kjk adds to
KOTOR's, written once in Rust. Any layout file can place it and set it
up, and the screen that shows it needs no code of its own to draw it.
A new kind of control always goes into the toolkit this way, and never
into the one screen that needs it first (`docs/UI-GUIDELINES.md`, "Where
a new control goes"). The components are these.
- `swatch` draws a square of one colour inside the control's frame,
  such as a skin tone or a hair colour to choose from. Its option
  `color` is the colour that it shows until the screen sets another one.
  The screen sets the current colour while the player uses it. A KOTOR
  campaign recolours the frame around the square with the rest of the
  layout, but it does not recolour the square.
- `slider` is a slider for any value, placed over KOTOR's own slider
  (such as `optsound:SLI_MUSIC`). Its option `look` is `volume`,
  `level`, `centred` or `squares`. `volume`, the default, keeps KOTOR's wedge,
  which grows from quiet to loud. `level` draws the slider's rim and a
  flat bar from the left end to the value, for an amount from none to
  full. `centred` draws a flat bar from a mark to the value, for a
  value whose normal is in the middle, such as an exposure. The mark
  sits at the option `centre`, or where the screen's value `centre`
  puts it, which also chooses the `centred` look. `squares` draws a row
  of 16 squares over five ticks. The squares are lit from the left end
  to the value, or from the screen's `centre` to the value when the
  screen gives one, and a longer tick then marks the centre. It has no
  thumb. A lit square has a whole outline and a partial fill, so a
  value laid over the squares stays readable. Its option `gap` leaves a share of the width empty in the
  middle, for a label laid over the slider, and the squares then stand
  in two halves. Every look is cut from the slider's own art and
  KOTOR's thumb.
- `scroll` draws KOTOR's scroll bar for rows that a screen lays out
  itself as copies of one row, such as the graphics menu's rows. The
  control is a copy of a KOTOR list box (such as
  `optfeedback:LB_OPTIONS`) with `kind = "panel"`, so it keeps the box's
  frame and its scroll bar's art. It has no options. The screen gives the
  values `count` (how many rows there are), `shown` (how many show at
  once) and `first` (the first row shown, from 0).
- `datapad` draws the datapad that the graphics menu sits in during
  play. Its option `part` is `back` or `front`. The `back` part draws the
  datapad's shadow on the world and the dark glass of its screen, so it
  goes first in the layout. The `front` part draws the screen's tint,
  scan lines, darker edges and corner glares over the menu, and then the
  datapad's body, so it goes last. The body is kjk's own art, the one
  exception to drawing every part with KOTOR's art. Its source and its
  renders are in `crates/ui/art/datapad`. The renders are built into
  the game and resampled to the window's height. The screen effects are
  textures that kjk makes itself. A KOTOR campaign shows the blue render,
  and a KOTOR II campaign shows the brown one.
- `list_table` shows a table of a mod in a KOTOR list box, such as
  `saveload:LB_GAMES`. It works only in the screens of mods
  (`ui/screens/*.toml`, `docs/modding-sdk/screens.md`). Its option `table`
  is the name of the table. Its option `columns` is a list of 1 to 12
  columns from left to right, such as
  `[{ width = 3 }, { width = 1, align = "right" }]`. Each `width` is a
  share of the sum of all widths. `align` is `left`, `center` or `right`,
  and `left` is the default. The list box draws the rows. The code of the
  mod gives the cells, which are texts, numbers and pictures. A row that
  has not arrived from the host yet is empty.
- `radial_wheel` draws a polar choice wheel driven by `UiDataBus` under
  `bind_prefix` (default `core.dialog`). Its options are `bind_prefix`,
  `slots` (2 to 8 wedges per page, default 6), `inner_radius`,
  `fill_color`, and `highlight_color`. It supports turning-ring
  pagination for long choice lists, tone tinting for dialogue tags,
  co-op `host_only` dimming and peer marks, and polar pointer
  hit-testing via `Component::hit_test`.

## What a component's paint can use

A component's `paint` is given the control, its options (`Placed`), the
control's state this frame, the painter and the draw list. These are the
parts of them that a component uses most.

- `rect_of(control)` is the control's box in layout pixels, as left, top,
  width and height. `painter.inside_frame(control)` is the part inside
  its frame, where its words go.
- `placed.option("NAME")` is an option as `read` wrote it down. It is
  `None` when the layout file leaves the option out.
- `state` holds what the screen and the stack say of the control:
  `focused`, `selected` (chosen), `disabled`, `hidden`, `value`, `text`,
  `fill`, `shown_colour`, `tint`, and the named numbers of `values`
  (`state.value_named`). `state.look` says how the control's usual look
  is changed: `greyed`, `refused`, `dimmed`, `pulsing` and `unmarked`
  (`paint::Look`).
- `painter.palette` is the skin's colours: `base`, `hilight` (the
  focus), `disabled` and `panel` (the dark fill behind words). They are
  KOTOR II's green or KOTOR's blue.
- `painter.color(Some(colour))` is a layout colour as drawn. It is
  recoloured for a KOTOR campaign as KOTOR II's art is.
  `painter.interface_colour()` is the colour of the interface's lines.
- `painter.pulse` is the focus's alpha this frame, from 0.2 to 1 and
  back. `painter.pulsing` is a pulsing border's alpha, from 1 to 0.4.
- `painter.textures.texture(source, name)` finds a texture by name and
  gives its id, and `painter.textures.size(id)` its size in pixels.
  `painter.source` is where the layout came from, which is where its own
  textures are read from. A picture the screen puts in is read from
  `Source::Campaign`.
- `painter.border(border, rect, tint, out)` draws a KOTOR frame, and
  `painter.badge(name, area, out)` draws an image as large as fits an
  area with its own shape.
- `painter.text_sized((font, size), words, rect, alignment, colour, out)`
  draws words, wrapped and aligned in a box, at a size of the font
  (`font_at`). `painter.text` draws them at the font's own size.
- `out.quads` is the draw list. A quad (`draw::Quad`) is drawn in order,
  over the ones before it. `Quad::solid(rect, colour)` is a plain
  rectangle and `Quad::image(rect, texture, colour)` a picture tinted by
  a colour, which is RGBA from 0 to 1. A quad also has `uv` (the part of
  its texture it shows, which can mirror it), `turns` (quarter turns),
  `spin` (a turn in radians about its middle), `clip` (a box it is cut
  to), `additive` (its colour added to what is under it) and `grey` (drawn
  in shades of grey). A quad has one colour. There is no gradient and no
  colour for each corner. A soft shape is a texture with its shape in its
  alpha, tinted.
- A texture that kjk draws itself, such as a glow or a pad's button, is a
  family of `icons::MADE`. An entry gives the start of the family's names,
  the function that draws a texture from its name, and the family's probe.
  The assets look every name up there before they read it from the game,
  so a new family is one entry and needs no other line.

## Making a component

These are the steps to make a new component.
1. **The code.** A component is a file in `crates/ui/src/components/`,
   next to `swatch.rs`, with a type that implements
   `components::Component`. The trait has three methods to write.
   `name` is the name that a layout file writes. `options` lists each
   option (`components::Opt`) with what it sets and how its value
   reads: the reader checks the option as the file writes it and turns
   it into the text the control keeps. `paint` draws the component into
   the control's draw list, after the control's frame and before its
   words, from its options and from the screen's `ControlState`. The
   trait's `read` finds an option in `options` and refuses one that is
   not there, so a new component does not write it. The new type is
   added to `components::ALL`.
2. **What the screen gives it.** What changes while the screen is open
   comes from the screen's `state`, as for any control. A component
   uses the fields that `ControlState` has already where one fits, such
   as `value` for a share from 0 to 1, `text` for words, `fill` for a
   picture and `shown_colour` for a colour. Any other number comes by
   name in `ControlState::values`, such as `values: vec![("origin",
   0.5)]`, and the component reads it with `state.value_named("origin")`.
   The component lists the names it reads in `Component::values`, with
   what each sets. A new component therefore never adds a field to
   `ControlState`.
3. **The look.** A component starts as a control like any other, from
   a `part` or a `kind`, so it has KOTOR's frame, font and sounds. The
   component draws only what KOTOR has no control for. It draws in the
   skin's colours (`Painter::interface_colour`, the layout's own
   colours through `Painter::color`), so that a KOTOR
   campaign recolours it. A component never brings art of its own where KOTOR
   has some (`docs/UI-GUIDELINES.md`, principle 1).
4. **The layout file.** A control names the component with
   `component = "NAME"`, and sets it up with an `options` table. The
   options are checked when the file is read. An unknown component or
   option is refused, and the error lists the ones there are.

   ```toml
   [[control]]
   tag = "SWATCH_SKIN"
   kind = "label"
   left = 300
   top = 200
   width = 24
   height = 24
   component = "swatch"
   options = { color = "#c8a070" }
   ```

5. **The control trees and the catalogue.** The painter leaves the
   control's mark as for any control, and the control tree gives the
   component's name in the field `component`. The catalogue draws the
   component in every story of a screen whose layout places it, with
   no step of its own.
6. **A story.** A new component is placed in the layout test screen
   (`data/ui/layouts/layout_test.toml`), and a story of
   `data/ui/stories/layout_test.toml` shows it. The swatches there are
   the example. Their colours come from their options, so the screen's
   Rust has no line for them.
7. **A probe.** A component that reads options or draws more than a
   quad gets a probe in `crates/ui_probes/src/probes/`, next to the probes of
   the layout files.

These parts of the modern character designer (on the branch
`character-designer-modern`) are drawn by its screen today. Each is a
candidate for a component.
- A scroll bar that stands on its own and shows where a set of rows is.
  KOTOR's scroll bar is drawn only inside a list box.
- A 3D view that the player can turn by dragging and zoom with the
  wheel. Its pose is `ui::vm::Pose`, which `game::gui_scene` applies.
- The hints of the screen's own pad buttons in the hint bar
  (`Screen::more_hints`).
- Pictures that kjk draws itself, such as the designer's face icons,
  named in a layout file in place of a texture.
