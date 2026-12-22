# Components

A component is a kind of control that kjk adds to
KOTOR's, written once in Rust. Any layout file can place it and set it
up, and the screen that shows it needs no code of its own to draw it.
A new kind of control always goes into the toolkit this way, and never
into the one screen that needs it first (docs/UI-GUIDELINES.md, "Where
a new control goes"). The components are these.
- `swatch` draws a square of one colour inside the control's frame,
  such as a skin tone or a hair colour to choose from. Its option
  `color` is the colour shown while the screen gives none. The screen
  gives the colour of the moment as `ControlState::shown_colour`. The
  colour is the colour itself, so a KOTOR 1 campaign does not recolour
  it, while the frame around it is recoloured with the rest of the
  layout.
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
  made textures (`icons::MADE`, the `kjk_datapad_` family). A KOTOR 1
  campaign gets the blue render and a KOTOR 2 campaign the brown one.
- `radial_wheel` draws a polar choice wheel driven by `UiDataBus` under
  `bind_prefix` (default `core.dialog`). Its options are `bind_prefix`,
  `slots` (2 to 8 wedges per page, default 6), `inner_radius`,
  `fill_color`, and `highlight_color`. It supports turning-ring
  pagination for long choice lists, tone tinting for dialogue tags,
  co-op `host_only` dimming and peer marks, and polar pointer
  hit-testing via `Component::hit_test`.
- `pad_diagram` draws a controller as a line drawing with a callout for
  each button: a thin leader from a dot on the button out to a short
  shelf, with what the button does written beside it. The controller
  presets screen shows a preset's bindings with it
  (`screens::pad_presets`). The controller is a generic one in the Xbox
  layout, seen from the front: a body with wide round shoulders, sides
  that lean out down to short grips ending in rounded points, a wide arch
  between the grips, the bumpers as thin bands that sit on the top edge and end at the shoulders' corners, and the
  triggers behind them. The body's outline is a run of curves
  (`pad_diagram::OUTLINE`) and the guide button is an empty circle. It
  is drawn from distances to those shapes into made textures
  (`icons::MADE`, the `kjkpadline_` family), in the interface's line
  colour and at the weight of the menus' own lines, so it is no maker's
  art and no image file. The Xbox outline never changes (a probe hashes
  its textures). Every other kind of pad has a drawing of its own
  (`components::pad_shapes`), in the same style and from photographs'
  proportions with no logo or printed words: the PlayStation 5's
  DualSense (touch pad, Create and Options, PS button), the PlayStation
  4's DualShock 4 (touch pad, Share and Options, PS button), the Steam
  Deck (screen, trackpads, STEAM and ••• buttons as plain shapes), the
  Steam Controller (Steam button, square trackpads, •••) and Nintendo's
  Pro Controller (minus, plus, Home, Capture). The Deck is drawn with the
  middle of its screen cut out behind two engineering break lines, which
  leaves its callouts more room; `pad_shapes::DECK_CUT` set to false
  draws it whole. Parts no binding uses have no callout. On those
  drawings View and Menu (Create, Options, minus, plus) have their
  callouts in the side columns. The face
  buttons have the marks of the pad in use (`pad_diagram::Shown::kind`):
  Xbox's letters, which the Steam Deck and the Steam Controller have
  too, PlayStation's triangle, circle, cross and square, or Nintendo's
  letters in their own places. Each pad's textures but the Xbox's end
  with its kind
  (`kjkpadline_body-playstation`). Its option `font` is the font of the callouts'
  words, `font.body` by default. The screen gives the callouts as the
  control's words (`pad_diagram::written`): for each button what it does
  alone and what it does with the chord modifier held, each clicked and
  held, then what it does while the power wheel is open (the four
  actions that act only there), on lines of their own in the power
  wheel's colour (`pad_diagram::WHEEL_COLOUR`, a muted lavender), then
  what it does otherwise with a gun ("With guns: Aim", a line each, only
  on a button that does another action with a gun; never "None") in the guns' colour
  (`pad_diagram::gun_colour`, each game's red), and
  whether each differs from the default preset. Those lines start "In
  power wheel" (`pad_diagram::IN_WHEEL`). Where the callouts' longer
  words would make the drawing's words smaller than their shorter ones
  (`pad_diagram::SHORTHANDS`: "In wheel", "Prev. interaction",
  "Throw/kata/feat", "Alt attack/Aim", "Draw/holster", and "LB hold:" for
  "With LB, hold:") would, `pad_diagram::plan_kind` gives every callout of
  the drawing the shorter words, so the two never mix on one drawing. The
  button's panel always has the longer. A mod's action name longer than
  the game's own longest words ("In power wheel: Previous interaction",
  or its shorter form on a drawing of shorter words) is cut short with
  "..." to the column, rather than widening it; the panel has the whole
  name. With the words' size chosen, the
  controller stands in the middle of the control where it keeps most of
  its width there, and the callouts of a column stand further apart where
  the height has room. What differs is
  drawn in the accent colour (`paint::accent`, KOTOR 2's gold): the words,
  the leader and the button itself. The screen may also name one button
  as lit, say that the rest is dimmed, and give the box of a panel it
  draws its own controls in (`pad_diagram::Shown`). The lit callout's
  words are dark on a band of the accent colour, its leader is thicker,
  and its button is filled. A dimmed drawing shows everything else at
  about a third. The panel's box is filled under the screen's controls,
  with a band behind its heading and a notch toward the callout. The left buttons' callouts stand in a
  column at the controller's left, with their words ending at one line.
  The right buttons' stand in a column at its right, with their words
  starting at one line. The two middle buttons' stand above the
  controller. Each leader leaves the controller along a path of its own
  (`pad_diagram::SPOTS`), and a column keeps the order of those paths, so
  no two leaders cross. `pad_diagram::plan` places everything for the
  control's box and the size the words are drawn at. It draws the
  controller as wide as leaves every callout on one line, and wraps a
  callout a press to a line where it must. Where a column is taller than
  the box, it draws the words smaller. The probes `pad_diagram_plan`
  (`kjk gui probes`) and `presets drawn` (`kjk sim probes`) check that
  every callout is drawn, that no words overlap and that no leaders
  cross, for every preset, from a 4:3 window to a 21:9 one and from small
  words to large.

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
  KOTOR 2's green or KOTOR 1's blue.
- `painter.color(Some(colour))` is a layout colour as drawn. It is
  recoloured for a KOTOR 1 campaign as KOTOR 2's art is.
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
- A list row (`paint::Row`) may end in boxes (`Row::boxes`, `BindBox`):
  a binding's buttons, each outlined, the one the cursor is on filled
  with the accent. `paint::box_places` places them for drawing and
  `paint::box_at` for the pointer, so a click lands on the box drawn;
  the screen's list counts them as a row's cells, so Left and Right step
  them.
- `ControlState::wash` lays one colour over a control's whole box after
  its frame and fill, under its words and rows (the gun's colour on the
  controller's lists in the "With guns" view).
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
   colours through `Painter::color`), so that it follows KOTOR 1's
   recolouring. A component never brings art of its own where KOTOR
   has some (docs/UI-GUIDELINES.md, principle 1).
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
