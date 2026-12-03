# The loop of editing a screen and looking at it

This page is the loop that a person or an agent follows while working on a
screen. There are two ways to look at a change.

- `kjk gui story MODULE --watch` draws a module's stories again about one
  second after a story file, a layout file, a capture or the design tokens
  are saved. It draws them without a window, a PNG and a control tree for
  each story, size and input (docs/UI-CATALOGUE.md, "UI catalogue").
- A headless `kjk gui catalogue` started without `--cmds` stays open and
  takes commands through its command file ("The fastest look at a 3D view"
  below). It is the way to see a story's 3D views, such as a head.

A change to a layout file needs no build. A change to Rust needs a build
(`cargo build -p launcher --bin kjk`), and the watch or the catalogue is
started again after it.

The commands below take a picture of the virtual screen alone with
`screenshot NAME screen`. That picture is the device's own pixels, such as
1920 × 1080 for the 1080p monitor. A plain `screenshot NAME` takes the
whole window instead, with the device's outline around a smaller copy of
the screen. It is the picture to use only when the outline matters.

## Working with the catalogue

**Working with the catalogue** (`kjk_game::catalogue_view`, its module
`collab`). Five things let an agent and the owner work on a story together.

### The agent bridge

When the catalogue starts, it creates three files
in a folder of its own and prints their paths. The folder is the run's
folder, under `catalogue/`, or `kjk-artifacts/catalogue/PID/` when the run
has none, with the catalogue's process id, so two catalogues never share
a file. The state file `state.json` is kept up to date while the
catalogue runs. The command file `commands.txt` is read by the catalogue
about ten times a second. The log `log.jsonl` has one line for each
change. Each catalogue also writes a pointer, the file
`kjk-artifacts/catalogue-bridges/PID.json`, named with its process id. The
pointer holds the paths `state`, `commands` and `log` and the `pid`. The
catalogue removes its pointer when it exits. When it opens, it also
removes the pointers of processes that are not running any more, which a
crash leaves behind. An agent that finds one pointer drives that
catalogue. An agent that finds several picks the one whose `pid` it
started, or whose state file shows the story it wants, and never writes
to the others. The agent never touches the window. It reads the state
file and appends lines to the command file.

### The state file

**The state file** is one JSON object. The state file is written whole
and renamed into place, so a reader never sees half of it. It is written
again only when something in it changed, and the words of the controls
count as something: a credit count that changes alone writes the file
again. Its `revision` counts the
writes. Its fields are `story` (`MODULE/NAME`), `game`, `size`, `device`
(the size's pixels), `factor`, `focus` (the focused control's
tag), `screens` (the open screens, bottom first), `outlines`,
`backdrop`, `backdrop_still` (`making`, `ready` or `failed: WHY` while the
backdrop is `play`, else null), `recording` (its `steps` so far and the `saved` stories),
`commands_read` (how many command lines the catalogue has read),
`last_command` (the last line, with `ok` and an `error` when it failed)
`tree_current` and `tree`. The `tree` is the control tree of a recent
frame in the format of "Control trees", with one difference: `back` is
null, because asking what Back does would close a screen. It is built
again when the frame's controls have changed and then stayed as they are
for 0.3 seconds. It draws the screens a second time to read the colours
behind the words, so it is not built while the controls keep changing.
The catalogue tells whether the controls changed from a number it works
out for each frame, without writing any text for them. `tree_current` is
true when the tree is of the frame the other fields describe. An agent
that needs the tree of a change reads the state file again until
`tree_current` is true. The colours of the words can be a moment old
while a control's focus pulses.

### The command file

**The command file** takes one command on each line. The catalogue reads
a line only when it ends with a newline, and ignores empty lines and
lines that start with `#`. The commands are `open MODULE/STORY`, `size
NAME`, `step STEP` (any step of `ui::catalogue::STEPS`, such
as `step press BTN_GAMEPLAY`), `outlines on|off`, `backdrop
plain|stripes|play`, `save [NAME]` and `console LINE`. `console` takes a
line of the console's script, such as `console wait views; screenshot
designer screen`, and runs it after the commands the run already has
(`console::Appended`). A picture lands in the run's folder, named as the
line names it. When commands come, the catalogue first looks at the
files it watches, so a file saved before a command is read again before
the command runs. A command that fails does not stop the
others. The state file's `last_command` and a line of the log with the
change `refused` say why.

### The fastest look at a 3D view

A headless catalogue started with no
`--cmds` stays open, and an agent drives it through its command file.
`kjk gui catalogue --story main_menu/at-rest --at 1080p --game tsl
--headless --size 1920x1080` prints the path of its command file. The
agent appends `console ui catalogue bar hide` once. After each change to
a layout file it appends `console wait views; screenshot NAME screen`,
and the picture of the virtual screen alone lands in the run's folder one
to three seconds later. A new headless
run for each picture takes about eight seconds.

### The log

**The log** has one JSON object on each line, with `n` (the line's
number), `seconds` (since the catalogue started), `source`, `change` and
`detail`. The sources are `keyboard`, `mouse`, `pad`, `console` (a `ui`
command of a run's script), `agent` (the command file) and `disk` (a
reload). The changes are `story`, `size`, `backdrop`, `outlines`,
`step` (a step taken, whether the owner's input made it or an agent
asked for it), `save`, `reload` and `refused`.

### Saving a tryout as a story

The input of the owner on the live
screen is recorded as steps, from the moment the story opened. A key
press becomes `key Down` and the other moves of the step `key`. Enter
on the focused control becomes `press TAG`, with the tag of that
control. A click becomes `press TAG`, with the tag of the focusable
control under the pointer, and a click on nothing is not recorded. The
wheel becomes `hover TAG` and `scroll NOTCHES`, where the control is the one
under the pointer. Typing becomes `type TEXT`. When the pointer moved the
focus onto a control and a later key depends on it, a `hover TAG` step
comes first. A step that an agent asked for is recorded too, so the
replay matches the screen. A click on a row of a
list becomes `row TAG N`, with the tag of the list and the number of
the row from 0 that the click moved the list's cursor to, and the step
clicks that row again. A raw key, mouse button or pad chord that no
key move comes with, such as `MouseBack`, becomes `raw NAME`. A raw name
that comes with a key move is not recorded, because the key's own step
makes the same move. A click on the main button is never recorded as raw.
`F11` or LB with the D-pad's down button, or the command `save`,
appends the recording to the end of the story file of the open story's
module, as a new story called `Tryout 2026-11-27 21:04` (UTC). The new story has the open story's screen,
games, captures and error, and its steps are the open story's steps
followed by the recorded ones. The owner can rename it in the file
later. Before it writes the story, the catalogue stages it again from its
steps and compares the controls with those on screen (their tags, places,
focus and words). The line of the log for `save` says `replays`. When the replay differs,
nothing is written, and the log's line says the first difference. The
screens are drawn after the frame's commands. So a `save` that comes after
another command or a reload in the same frame waits for the next frame,
and the commands after it wait with it. The save key also saves only once
its frame is drawn. The replay is then compared with a frame that shows
every step before the save. The recording goes on after a save, and it ends when
the story opens again. `hover TAG` is a step of `ui::catalogue::STEPS` that
moves the pointer to the middle of a control.

### Hot reload

The catalogue looks every half second at the open
story's file in `data/ui/stories`, the folder `data/ui/captures` and
`data/ui/tokens.json`. When one changed, it reads the story again, stages
it again at the same size and takes the steps of the tryout once more.
The window shows the result. A story file that does not parse, or that
no longer has the story, is reported in the log as `reload refused` and
the old screen stays, and a notice says why. Saving a tryout does not
reload. The files watched are listed in `sources` in `kjk_game::story_watch`.
They include the folder of the layout files (docs/UI-LAYOUTS.md). The
tokens file changes what a layout file draws where the file names a
token. The screens read their palettes from the code, so a change there
only stages the story again.

### Outlines

`F9` or LB with A (`LB+South`), or `outlines on|off`,
draws a frame around every control of the current frame, each with its
tag in a black box. The frames of each open screen have their own
colour, and the focused control's frame is orange and twice as thick. The
frames are drawn from the same marks as the control tree. Their lines
and tags are sized in the window's pixels, so they read the same at
every size. The text beside a frame comes from `label` in
`collab/outline.rs`, where the lint of
https://github.com/kjk-engine/roadmap/issues/24 adds the numbers of the
rules a control breaks.

### Backdrops

`F10` or LB with the D-pad's up button, or `backdrop
plain|stripes|play`, changes the backdrop behind the screens. Plain is
black, as the catalogue has always been. Stripes are diagonal bands of two
greys. Play is a frame of the game world, so that the see-through parts of
a KOTOR panel, and a HUD, show what the player sees behind them.

### The still behind the play backdrop

**The still behind the play backdrop** is a picture of the world with
the HUD hidden, made by kjk itself. The catalogue runs `kjk play --stage
STAGE --headless --size WxH` with `wait world; ui hotkey hide_interface;
wait 240f; screenshot still; quit`, where `WxH` is the device's pixels of
the chosen size. A thread starts the run, so the catalogue never waits
for it. The screens show the plain backdrop until the picture is ready,
and the state file's `backdrop_still` says `making`, `ready` or `failed:
WHY`. The picture is kept in `kjk-artifacts/catalogue-stills/STAGE-WxH.png`,
so each is made once for each stage and size. It is never committed,
because it holds the game's art. The stage comes from the start of the
name of the story's capture for the game: `endar-spire` is `end_m01aa`,
`taris-apartment` is `tar_m02af`, `taris` is `tar_m03ae`, `nar-shaddaa`
is `301nar`, `telos` is `202tel` and `floors-stage` is `floors`. A story
without a capture of that kind uses `tar_m03ae` on KOTOR 1 and `301nar` on
KOTOR 2. The table is `stage_for` in `collab/backdrop.rs`. A still that
failed is not tried again until the catalogue starts again. The folder
of the failed run stays next to the picture's place, named
`making-STAGE-PID`, so that its log can be read. A headless run turns to
the play backdrop with the console's `ui raw F10`, pressed twice from
plain, and takes its picture with `screenshot NAME screen` once the state file's
`backdrop_still` says `ready`.
