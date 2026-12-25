# The UI catalogue

This page is the UI catalogue: the stories of every screen, the control trees that the checks read, the captures of play, and the catalogue that opens a story live in the game. The loop of editing a screen and looking at it is on its own page, docs/UI-LOOP.md. The rest of the screens are described in docs/UI.md.

## Control trees

**Control trees** (`ui::render`). `kjk gui screen` writes a control tree next to its
PNG, a JSON file of the same name. `kjk gui sweep --out DIR` draws every
layout at rest at its own size into `DIR/<game>/`, a PNG and a control
tree each. A tree holds no pixels, so it can be committed where the
picture cannot. The same state gives the same PNG and the same tree,
byte for byte. Agents read the tree instead of guessing from the
picture, and the UI lint (docs/UI-GUIDELINES.md) checks it. Format 1:
- `shown`: the game, and the screen and its steps (or the layout, from
  the sweep). `window`: the picture's size in pixels.
- `focus`: the top screen's focused control. `back`: what Back does
  there, the screens open after it (top last) and the intents it
  raised. It is null in the sweep.
- `layers`: each open screen, bottom first, with its `screen`, its
  `layout`, its `scale` (window pixels to a layout pixel) and its
  `controls`, in paint order. A hidden control is not listed.
- A control: `tag`, `id` (-1 for the layout's root, and for what kjk
  draws itself outside any layout: the reticle `RETICLE`, the hit marker
  `HIT_MARKER`, the arcs of a targeted block `BLOCK_ARCS`, the perfect
  block mark `PERFECT_BLOCK`, the bars over an enemy's head
  `STAMINA_BAR` and `HEALTH_BAR`, and the host's request card
  `REQUEST_CARD`), `kind`, `rect` (left,
  top, width, height in window pixels), `focused`, `disabled`, `strref`
  (the talk-table entry its words come from, if any), `focusable` and
  `moves`. `moves` gives the control that up, down, left and right lead
  to, as the stack moves the focus (`MOVETO`, else the nearest control
  that way). Only the top screen's controls that can take focus have
  them. A list box takes up and down itself row by row before its
  `moves` apply.
- `words`: each block of words the control set (one for each row of a
  list), with its `text`, `font`, `rect`, `color` (RGBA as drawn, the
  focus's pulse in its alpha) and `background`. `background` is the
  darkest and the lightest colour behind the words, read from the
  picture drawn without any words. `body_height` is the font's body
  height in window pixels. It is the rows from the top of its tallest
  letter to the bottom of its lowest one (the digits and the letters A
  to Z, both cases). The letters are drawn by the renderer in the words'
  colour, on a line that starts on a whole pixel, over the commonest
  colour behind the words in that picture. A pixel counts only if its
  contrast with that colour is
  above 2 to 1, so a dark outline on a dark background does not add to
  the height. This is the measure docs/UI-GUIDELINES.md uses.

## UI catalogue

**UI catalogue** (`ui::catalogue`). Every module of `ui::screens` has a
story file of its own name in `data/ui/stories`, and the approved test
`ui_catalogue` fails when one is missing. A file gives the module's
status in the audit (`not started`, `needs work` or `audited`), its
notes, and its stories. A story is a named state of a screen: its
`name`, the `screen` as `screens::open` names it, the `steps` that
`kjk gui screen --step` takes, the `games` it is drawn on (both by
default) and, for the message screen, an `error`. A story may also start
from a capture of play instead of stand-ins (below). Every module has at
least one story. A module that is only a part of other screens (the
companion places, the filter, the tab and the menu bar) has stories that
open the screens drawing it. Each story is drawn at the five sizes of docs/UI-GUIDELINES.md
(`catalogue::SIZES`: `deck`, `1080p`, `4k`, `4x3`, `ultrawide`) and with
two inputs (`pad`, its hints shown, the Steam Deck's buttons on `deck`;
`mouse`). The screens keep their size at any desktop scaling, so a 4K
monitor at 200% draws the same picture as a 4K TV and the two share the
size `4k`. `kjk gui list [--json]` lists the modules, their
statuses and stories, and the sizes and inputs. It then lists what breaks
the catalogue's rules (`ui::catalogue::check`, the rules of the approved
test `ui_catalogue`) and fails when something does. A story's steps are
read with its story file, so a step that does not read is such a fault. `kjk gui show MODULE`
gives a module's notes and its stories' steps. `kjk gui story MODULE
[STORY] [--at SIZE] [--input pad|mouse] [--game k1|tsl]` draws stories,
a PNG and a control tree each, into
`kjk-artifacts/gui/catalogue/<game>/<module>/<story>/<size>-<input>.png`.
With `--watch` it keeps running. It draws the stories again each time
their story file, a layout file, a capture or the design tokens change
(`kjk_game::story_watch`), and says how long the drawing took. It keeps
the games' assets between drawings, so a change to a layout file shows
in about a second, where a new run takes about two.
`kjk_game::story_stage` stages a story, so that the in-game catalogue
stages stories as the shell does. The step `wait SECONDS` lets that many
seconds of the screens' clock go by in one frame, so that the credits
have risen. The step `key ScrollDown` or `key ScrollUp` scrolls the
focused list by one line. The step `scroll NOTCHES` turns the wheel over
the control under the pointer by that many notches, and a positive number
scrolls down. The wheel's own notches in `UiInput` count the other way,
with up positive, and the step turns them round.

### Adding a step

Every step is one entry of `ui::catalogue::STEPS`. The entry gives the
step's form and what the step does to the staged screen. The form is the
step as a story file writes it, such as `row TAG N`. A word in capitals
is a place the step fills, and words between bars, as in `banner
break|ready`, are a choice of one. `N` and `CLASS` are whole numbers. `X`,
`Y` and `NOTCHES` are numbers. `SECONDS` is a number not below 0. `TEXT`
is any words or none, and any other place is some words. The form reads
the step from its story file and writes it back, so a new step needs no
other code. A step that needs something only the game knows, such as a
stand-in lobby, asks the stage's `ui::catalogue::Source`, which the game
crate implements once in `kjk_game::story_stage`. Such a step needs a
method on `Source` as well, when no method gives what it needs.

## Captures of play

**Captures of play** (`ui::catalogue::Capture`, `data/ui/captures`). A
capture is part of the UI's view model at one moment of a real run,
written as JSON with the window it was drawn in. It holds numbers, the
names of textures and kjk's own words, but no game art and no text of
the game's, so it can be committed (AGENT.md forbids committing the
game's files and dumps of them).

### What it keeps

A capture keeps only what the stories of captures
draw (`Capture::of`). It keeps what stands over play, the galaxy map,
the pad in use and the settings of the display and the feedback. It
also records the screens open when it was taken (`screens`), and keeps
what those screens draw. The pages of the in-game menu keep the party.
The equipment, inventory, character and abilities pages keep the whole
of the member shown. The other pages keep only what the tab bar shows
of that member: the portrait, health, Force points, name, classes and
level. The journal keeps the quests, the map page its map, the action
bar page its setup, the store its wares, a container its items, a
computer its words, and the upgrade bench the items and the bench. A
capture leaves out the key bindings, the camera's and the sound's
settings, the dialog and combat logs, the new game's row and the saves
on disk. A story that needs another field adds it to `Capture::of`.
The fields that are as a new view model's are not written. The 38
captures of play took 15.2 MB before 2026-11-28 and took 0.43 MB
after.

### The game's words

The view model holds the game's words as bytes,
and kjk's own words as text. Some text fields, such as the area and
the name of a save's summary and the lines of the logs, also hold the
game's words, so every text field is looked at. Each line of the
install's talk table found in those words is written as its number
(`{"$talk": 1234}`) and read back from the install when a story is
drawn (`ui::catalogue::TalkTable`). A line shown with its braces taken
out says `"unbraced": true`. A line shown with the spaces at its start
and end taken out, as the games show journal entries and item
descriptions, says `"trimmed": true`. A line in a text field says
`"text": true`. A line is found where it stands between the ends of
words, so words joined from lines are written as their parts, as
`{"$parts": [{"$talk": 1234}, ": ", {"$talk": 5678}]}`. A line of one word
is only found when it is all the words of the field, so that kjk's own
"Attack bonus for 6 seconds" keeps its "Attack" and "seconds" as
words. A line of the conversation log, the speaker's name and the line
said, is written as its parts too. A line with tokens is written with
what fills each token, so the status summary's "Experience Points (XP)
Received: 50" is `{"$talk": 42438, "filled": ["50"]}`. A token may be
filled with nothing, as with a name the game left empty. A line that
starts with a token, such as KOTOR 2's "<FullName> is laying in the
med-bay", is found by its words after that token, and the word just
before them fills the token. A run of words is looked at only when it
has three bytes or more and a letter among them, so pairs of numbers
such as a character's health stay as they are. The settings are
written as they are.

### The check

`kjk gui captures` reads every capture against the talk
table of each game installed, and fails when a capture holds words of
a line of its own game's talk table. Words that are a line of the other
game's talk table are listed as notes, because kjk's own words may be
lines there: the floors stage names its KOTOR 2 floors ("TSL Malachor
V") in a KOTOR 1 capture. `ui capture` makes the same check before it
writes a file, and also checks that the file reads back the same.
`kjk gui captures --rewrite` writes every capture again from what it
holds, so that a change to what a capture keeps reaches the files
without playing the game again.

### Taking one

The console command `ui capture NAME [FOLDER]` writes
the view model of that moment to `FOLDER/NAME.json`. Without a folder,
it writes into `data/ui/captures` of the checkout the game was built
from. A build away from its checkout has no such folder, so the
command then fails and says to name one. A name is letters, digits,
`-` and `_`. The command works in a `--cmds` script and in a headless
run. Run such a script with `KJK_SETTINGS` naming a copy of the
settings file, so that its `ui set` commands do not change the
player's own settings. The game fills the action bar and the key hints
for the input in use, so a story drawn with both inputs needs two
captures of the same moment: one taken with the mouse and one taken
after `ui pad xbox`. For example, the captures of the HUD's and the
wheel's stories were taken with `kjk play --stage 301nar --class jedi
--power 9 --power 21 --power 26 --force-points 3 --item
g_i_medeqpmnt01=3 --item g_w_fraggren01=2 --hostile exchangethug2
--size 1920x1080 --headless --cmds 'wait world; wait 40f; ui target
exchangethug2; wait 30f; ui powerwheel hold; wait 30f; ui capture
nar-shaddaa-low-force; quit'`, and again with `ui pad xbox` after
`wait world` and the name `nar-shaddaa-low-force-pad`.

### A story from a capture

A story is one situation, such as a
hostile target held, and names a capture of it in each game it is
drawn on: `capture = { k1 = "taris-lower-city-target", tsl =
"nar-shaddaa-target" }` for the mouse, and `pad_capture` the same way
for a pad. A story with captures is drawn on both games unless its
`games` says otherwise, so the catalogue shows the situation in each
game's own look. A capture records the game it was taken in. Its view model is
then the capture's, and none of the stand-ins is added. A story with a
`capture` and no `pad_capture` is drawn with the mouse alone. The
`pad KIND` step renames the pad glyphs a capture holds
(`kjkpad_<kind>_<chord>`) for that pad, so a capture taken with an Xbox
pad shows the Steam Deck's buttons at the `deck` size. The story then
takes its own steps on top, such as `set display.target_top false`.

### What is drawn over play

The screen `play` (`catalogue::PLAY`)
draws everything that stands over play, with the screens of the
stack among it, over a plain background. The game and the catalogue
both stack a frame through one function,
`ui::over_play::OverPlay::compose`, so a story shows what play shows.
First come KOTOR's HUD and its floating target block, the words
floating over creatures, the area transition panel, the power wheel
and the arena's line and panel. Then come a terminal's camera feed, a
bark, the status summaries, the conversation and the host's request
card. The screens of the stack come next. The banner of a break or a
ready check and photo mode's corner lines stand over the screens. Each
layer under the screens is an entry of `over_play::UNDER`, and each layer
over them an entry of `over_play::OVER`. An entry names the module and
the layout it draws, when it shows, and the method that draws it, so a
new layer is one entry and its method. A
conversation hides the HUD and what stands with it, barks and the
summaries. A minigame and a fade hide the HUD and the summaries in
play too, but a capture does not record them, so the catalogue never
draws them. Photo mode hides everything over play but the power wheel
and its own lines. The stories of play start from a capture. The
step `feed on` turns a terminal's camera feed on, as the game does
while a computer conversation shows a camera. The step `keep asks`
opens the "Keep these settings?" box over the graphics menu, as the
game does after a change that slows the world down. The step `photo on`
turns photo mode on, with the corner lines it first shows. Some layers
last a fraction of a second in play, or need a second player, so no
capture holds them. Steps fill them as the game does, with stand-in
values. `reticle cross` shows a blaster's reticle; the other families
are `prongs`, `brackets`, `lines`, `ring` and `dashes`. `hit kill`
flashes the hit marker of a kill; the other marks are `turned`, `hit`,
`strong` and `strong-kill`. `block arcs` shows the arcs of a targeted
block against a swing from the left, with the camera turned to it.
`perfect block` turns the perfect block mark on. `duel bars` puts the
health and Stamina bars over the heads of two enemies. `request card`
shows the host's card for the second player asking the host into a
conversation with the game's first companion. `banner break` shows the
banner of a break the second player called, and `banner ready` the
banner of a ready check the second player asked for. `reply N`
focuses the conversation's Nth reply, counting from 1, as the arrows or
the pad do. `reply marks` shows the conversation as a session of more
than one player does, with the second player's name beside the first
reply, a second reply that only the host can take, and the Leave row.
`immersive` shows the conversation in the Immersive conversation style,
and the bark as the barks of three people. The wheel takes three
steps of its own. `wheel at N` highlights entry N, counting from 0.
`wheel pick NAME` highlights the first entry whose name holds NAME,
such as `wheel pick Stun`. `wheel close` shuts the wheel. The pointer
goes to the highlighted entry, and the arc of the entry highlighted
before goes away, because only the game knows an entry's arc.

### The check

The approved test `ui_catalogue` fails when a capture a
story names is missing, does not read, reads otherwise once written
again, was taken in another game than the story is drawn on, or was
taken with the wrong input. A story with captures must name one for each
game it is drawn on, with each input, and must open its screen on its
capture. It needs no game data, so it
reads each line of the talk table as stand-in words (`talk 1234`,
`ui::catalogue::StandInTalk`).

## The catalogue in the game

**The catalogue in the game** (`kjk_game::catalogue_view`,
`ui::virtual_screen`). `kjk gui catalogue [--story MODULE/STORY] [--at
SIZE] [--game k1|tsl]` opens the game on one story, live. The story is
`MODULE/NAME`, where the name may be the story's slug, such as
`options/gameplay-page`. Without `--story` it opens on the list of
stories (below). `--at` names the size it opens at (`1080p` by default).
`--headless --cmds '…'` work as for any run (docs/RUN.md).

### The virtual screen

The story is staged with
`kjk_game::story_stage::Staged` in a window of the chosen size and scale
factor from `catalogue::SIZES`, whatever the real window is. A second
camera draws its draw list into an image of the device's exact pixel
size, through the same material the game uses (`ui_material`). The
window shows that image. The screen takes the mouse, the keyboard and a
pad. It runs in real time and plays its sounds. When its last screen
closes, the catalogue goes back to the list of stories.

### The list of stories

**The list of stories** (`ui::screens::catalogue_list`). The list is a
screen of KOTOR's own skin, drawn on the save list's layout, so it
follows the game that is shown (KOTOR 1 or KOTOR 2) and works with the
mouse, the keyboard and a pad. It has a row for each screen module, with
the module's status from its story file on the right, and under it a row
for each of the module's stories, written after a dash. The panel on the
right names the module and its status, and the games the pointed story is
drawn on. Open, or the pad's A on a row, opens the story live with its
steps taken. Open on a module's row opens the module's first story. A
story that is not drawn on the game shown opens on its first game. The
list has a story file of its own, `catalogue_list`, as the approved test
`ui_catalogue` asks of every screen. The stories come from
`ui::catalogue::read_all`, through the view model's `catalogue`.

### Back to the list

`F8` or the pad chord LB with B (`LB+East`) goes
back to the list from any story. The list opens with its cursor on the
story that was open. The story that was open stays the one the next
chord returns to.

### Fit to the window

The window shows the whole device, as large as
the window allows with the device's outline around it, in the middle,
with black bars where the shapes differ (`virtual_screen::place`). Its
corner is on a whole pixel of the display. The catalogue has no other way
of showing a device. Whether a text can be read on a Steam Deck or a TV
is the UI lint's to say (https://github.com/kjk-engine/roadmap/issues/24),
from each text's height in the control tree.

### The pointer

The window's pointer is mapped into the image
(`virtual_screen::Placement::to_image`) and then into the virtual
window's logical pixels, so a click lands on the control it is over. A
pointer in the black bars or on the outline is not over the screen.

### Keys

`F6` or the pad chord LB with Y (`LB+North`) changes to the
next of the five sizes, and `F8` or LB with B (`LB+East`) back to the list of stories. `F12` or
LB with the d-pad's right (`LB+DPadRight`) hides the status bar or shows
it again. A size change keeps the screen as it is: the stack is stepped
in the new window and lays itself out again. The keys are the table
`KEYS` in `catalogue_view.rs`, one row for each, with a key and a chord.

### The status bar

**The status bar** (`kjk_game::catalogue_view::chrome`). A bar along the
bottom of the window always says which story is open and on which game,
the device, the backdrop, and whether the outlines are on. The device
is written with its resolution, for example "Steam Deck, 1280 × 800"
(`ui::device_frame::describe`). Under that, the bar lists every
key of the catalogue with what it does. It lists the keyboard's keys
when the keyboard or the mouse was used last, and the pad's chords when
the pad was used last, so "LB + Y" stands for the chord `LB+North`. The
bar is drawn in the window, in KOTOR's own font taken from the screens
on show, and never in the image. It takes room of its own: the image is
placed in the window above the bar, and a click on the bar does nothing.
Its letters are a whole number of the font's pixels to each display pixel,
about 34 display pixels tall, so they stay sharp and readable on a
Retina display. The bar does not change the picture, the control trees or
the bridge's state of the story.

### Notices

When the device or the backdrop changes, whatever
the cause, a notice in the middle of the window says what it changed to,
stays for 1.8 seconds, and then fades out in 0.6 seconds. Hiding the bar
gives a notice that says which key shows it again. `ui catalogue bar
show|hide|toggle` does the same from a script, and `ui nav` or a pad
chord switches the bar to the pad's chords.

### The device frame

**The device frame** (`ui::device_frame`). The window draws an outline
of the device around the image: a Steam Deck's body of 298 × 117 mm with
its d-pad, two sticks, four buttons and two trackpads, a monitor with its
bezel and stand, a TV with a thin bezel and two feet, a 4:3 monitor with
a wide bezel, or an ultrawide monitor. Each part is measured in
millimetres from the screen's corner, and the screen is the size of the
device's typical screen (`virtual_screen::inches`). The drawing is flat
shapes and outlines in neutral grey. The image is scaled so that the
whole outline fits the window (`virtual_screen::View::margin`). A click
on the outline is not a click on the image, because the mapping only
accepts points inside the image.

### A pad alone

Every step works with a pad and nothing else. The d-pad
moves through the list, A opens a story, the screen takes the pad as in
play, LB with Y changes the device, and LB with B goes back to the list.
A headless run does this with `ui nav up|down|activate` for the d-pad and
A, and `ui raw Pad:LB+North` (or `LB+East`) for the chords.

### Console

`ui catalogue size NAME|next`, `ui catalogue overrides
on|off|toggle` and `ui catalogue bar show|hide|toggle` do the same from a
script. The `ui`
commands that move the pointer (`ui pointer X Y`, `ui click X Y`, `ui
down`, `ui drag`, `ui up`) take points of the window, and the catalogue
maps them as it maps the mouse. `ui press TAG`, `ui nav`, `ui raw`, `ui
type` and `ui back` reach the screens. A dump has the fact `catalogue`,
with the size, where the image stands in the window and the focused
control.

## 3D views in the catalogue

**3D views in the catalogue** (`kjk_game::gui_scene`, `want_staged`). Some
screens draw a 3D model inside a control: the main menu's figure, the
character sheet's party member, the upgrade bench's item, the party
selection's companion, character creation's class tiles and its character
figure, and the galaxy map's planets. The catalogue draws them with the
same code as play. Each view gets an image of the control's size in the
virtual screen's pixels, and a camera of its own on a render layer that
the catalogue's cameras do not draw (layers 14 and up). The views move in
real time, and they are made again when the size changes, when another
story opens, and after a hot reload. Going back to the list puts them away.

### Stand-ins

A story without a capture opens its screen on stand-ins: a view model
filled as play would fill it for that screen. A screen that needs them
names a function of its own module in its entry of `screens::SCREENS`,
such as `pazaak::stand_in`. The function fills the view model. What only
the game knows, such as character creation's tables or the party's
companions, it asks of `ui::catalogue::Source`. The probe
`screen_registry` stands each screen in with a source that records what
it was asked.

With no game running, the character sheet shows the
default main character in plain clothes on the sheet's stage. The party
selection shows its companions in their own bodies. The upgrade bench
stories `upgrade:7` (a blaster pistol) and `upgrade:9` (a lightsaber)
open on an item with a model.

### Seeing a story's 3D view without a window

`kjk gui story` draws on
the CPU and shows a 3D view as a white box. A headless catalogue run
draws it: `kjk gui catalogue --story main_menu/at-rest --at deck --game
k1 --headless --size 1280x800 --cmds 'ui catalogue bar hide; wait views;
screenshot menu screen; quit'`. The picture `menu.png` is the virtual
screen alone, 1280 × 800 pixels (docs/UI-LOOP.md). The catalogue publishes the state `views`, so `wait
views` waits until every 3D view that the story's controls ask for is
read and in its place, or could not be read. It then waits until the
views are drawn whole, as the main menu's first showing waits
(`lifecycle_view::PictureWait`): four frames and every pipeline
compiled, or 30 seconds at most. A story with no 3D view is ready at
once. On the character creation's class step this takes about 2
seconds, where a fixed `wait 240f` took about 6. The console's `ui
catalogue bar hide` shows no notice, so the picture has none over it.
