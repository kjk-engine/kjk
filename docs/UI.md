# The game's screens (`ui`, `game::ui_view`)

KOTOR's own `.gui` layouts, drawn by our GUI runtime over the live world.
[`UI-GUIDELINES.md`](UI-GUIDELINES.md) holds the principles and the numbered rules every screen is held to.

The tools for making a screen each have a page of their own.

- [`UI-LAYOUTS.md`](UI-LAYOUTS.md) describes kjk's layout files, their
  fields and repeated controls, the design tokens and the fonts.
- [`UI-COMPONENTS.md`](UI-COMPONENTS.md) describes the components, what a
  component's paint can use, and the steps to make a new one.
- [`UI-CATALOGUE.md`](UI-CATALOGUE.md) describes the stories of every
  screen, the control trees, the captures of play and the catalogue in the
  game.
- [`UI-LOOP.md`](UI-LOOP.md) describes the loop of editing a screen and
  looking at it, with the watch, the headless catalogue and its command
  file.

A new screen is a module in `crates/ui/src/screens/` and one entry in
`screens::SCREENS`. `screens::open` and the story stage read that table,
and the options pages are in it too. A screen that needs stand-in data
in the catalogue names a function of its own module in its entry
(`screens::StandIn`, docs/UI-CATALOGUE.md, "Stand-ins").

- **`fmt_odyssey::gui`** reads a layout; **`asset_odyssey::font`** a TXI
  bitmap font. Child extents are relative to the root; the frame is
  640 × 480 unless the root reaches past it (`mainmenu16x12`, `mipc28x6`).
- **`ui`** (no Bevy, no sim): `paint` turns a layout plus each control's
  `ControlState` into a `DrawList` of quads; `raster` draws one on the CPU
  (probes, `kjk gui render`). `screen::Stack` holds open screens: focus by
  `MOVETO` then direction, the pointer, lists, edit boxes, the veil;
  screens raise `Intent`s. A layout drawn under a screen (the in-game
  menu bar, `Screen::under`) has its controls renumbered past the
  screen's, so that the screen's `MOVETO` links never lead to the bar's
  tabs. `screens/` has every screen; `vm::ViewModel` is
  all they read. `assets::GuiAssets` resolves layouts, textures, fonts,
  2DAs and the talk table.
- **`game::ui_view`** steps the stack each frame and draws its layers
  (and KOTOR's HUD under them in play) on the GPU with its own material
  (`ui_material`, `ui.wgsl`), a camera of its own. A layout is drawn
  as KOTOR draws its screens (reone's centred scaling mode): at its own
  size, a layout pixel a window point (two screen pixels on a Retina
  display), centred on whole pixels, and only scaled down in a window
  smaller than it (`draw::fit`); its fonts, borders and list rows keep
  the sizes the layout gives them. Where the window draws a frame
  larger (`draw::scale`), the menus' and pages' words stay at their
  fonts' own size, a font pixel a window pixel (`Stack::step`,
  `Sizing::text`, `Font::scaled`), as KOTOR 2 draws them at
  1280 × 1024: the owner's call (2026-11-09, "a bit more elegant"). The
  conversation, barks and the HUD keep the frame's scale. The HUD's frame is the window, and
  its controls are placed as KOTOR 2 places them (`ui::screens::hud::place`). The layout is
  stretched to the window. Then Aspyr's rule narrows each control towards the side of the
  window it stands on, by the window's shape over 4:3, so that each piece keeps its shape.
  The combat queue and the action description narrow towards the middle instead. By default
  kjk keeps the target block at the top centre, with the area name under it, as suits its
  real-time play (the Interface option "Target block at the top centre"; off, the block
  floats over the target as KOTOR 2's does). With "Maintain image aspect ratio" on, a picture of
  the game's own HUD that the rule would widen keeps its shape too. The conversation's and a bark's frames
  are the window's shape at the layout's height, stretched to fill it
  (`draw::fill`, `DrawList::fill`; their sizes the owner's calls, below).
  Crisp: a texture is read Catmull-Rom where enlarged and from its
  mipmaps where shrunk, and a shape (a font, one-colour line art:
  `raster::Pixels::shape`) keeps its edge one screen pixel wide. `raster`
  samples and places the same way, so headless pictures match. Blended as KOTOR's,
  in gamma space: the screens draw into an image of their own, their
  art's bytes unconverted, and `ui_composite` lays it over the world,
  which keeps encoded values as well (`scene::encoded_view`):
  `screens + (1 − alpha) · world`, so translucent panels are as dark as
  the games' and `raster`'s. 3D views (`gui_scene`) draw into images that
  keep their encoded values, read like any other texture. Plugins fill the view-model: `character` (sheet, map, chargen's
  2DAs), `loot`, `merchant`, `script_screens`, `hud`, `settings`,
  `save_view` (the saves on disk, what a save now would be called);
  `session_flow` starts sessions from the menu, and loads saves.

The skin (`ui::skin`): a KOTOR 1 campaign's screens are KOTOR 2's layouts
and art, recoloured to KOTOR 1's colours ("blue steel": brass to blue
metal, KOTOR 2's greens and teals to KOTOR 1's blue, its palette onto
KOTOR 1's). KOTOR 2 is required: without it the screens are not drawn,
and the log says why. KOTOR 2 is read as installed, `override/` included
(restored content such as TSLRCM).

- A screen names its KOTOR 1 layout; `skin::moved` gives KOTOR 2's in its
  place: the same name with `_p`, but for the three KOTOR 2 named apart
  (`skin::RENAMED`: the main menu, the party selection, the advanced
  graphics options). Screens are written for KOTOR 2's controls. A layout of the
  campaign's own world stays the campaign's, drawn with its art
  (`skin::own`). The galaxy map is one, because its buttons are its
  planets. The loading screen is the other, because KOTOR 1's pictures have
  a slot for its bar. A layout drawn under
  a screen's (the bar) is read from where the screen's came from.
- A layout from an override folder (the game's own or a Workshop item's)
  is a mod's, unless it is one of the files Aspyr's update ships there
  (`vfs::resolver::STOCK_OVERRIDE`, by name and size). Aspyr's five
  layouts must match by their bytes too (`STOCK_LAYOUTS`), because a mod
  that only changes numbers keeps a layout's size. A mod's layout is
  stretched plainly, as KOTOR 2 stretches it, without kjk's keeping of
  pictures in shape: widescreen mods narrow their pictures for that
  stretch. The main menu adds Aspyr's build notice to a layout without
  one, so the build shows.
- A layout's own textures, fonts and words come from KOTOR 2; what a
  screen puts in (portraits, icons, item names, its words) from the
  campaign's. An item template only a module's own archives hold (a story
  item, Tatooine's star map datapad) is read from that module wherever
  the item is carried, as KOTOR's save keeps the item whole
  (`GuiAssets::item`; issue 165).
- A list's scroll bar is drawn as KOTOR 2 draws it, in both games, in
  the skin's colours (`Painter::scrollbar`, `paint::bar_parts`). The bar
  is drawn four fifths as wide as its place in the layout, about the
  place's middle. The bar's frame (`BORDER`) stands between an arrow at
  its top and an arrow at its foot. The thumb stands inside the frame, in
  from its edges by the frame's dimension, and it is as long as the share
  of the rows that shows. A list of rows to pick, such as the save list,
  shows its bar at all times while it has rows, also while every row
  shows, and the thumb then fills the frame; an empty list has no bar. A
  menu's list of words to read, such as an item's description, also shows
  its bar at all times, as KOTOR 2's menus do (`Painter::menu`). A popup's
  message, and words to read elsewhere, show their bar only while the
  words do not fit. Both arrows show whenever the bar does, and they pulse
  at the alpha of KOTOR's pulsing borders (`Stack::pulsing`). Clicking a
  scroll bar's arrow steps the list one row (or line, for read lists), and
  holding the button down over the arrow repeats after a short delay. Each
  arrow takes clicks across the whole width of the bar's place, so the
  thinner bar is as easy to hit. The conversation's replies, the console's
  log and the rows of the `scroll` component show their bars only while
  they do not fit.
- A list box's frame stops 1 before the place of a scroll bar that stands
  inside the box at its right or at its left (`Painter::list_frame`). The
  bar then stands outside the frame, as in KOTOR 2. The frame leaves that
  room only while the bar shows (`Painter::bar_shows`). A popup's message
  whose words all fit has no bar, and its frame takes its whole box.
- KOTOR 2's full screens are opaque 800 × 600 frames, black round them in
  a larger window. The in-game bar shows the party member the pages show:
  portrait, vitality and force, name, and each class it has with its
  levels in that class (a Soldier who became a Jedi Guardian shows both
  lines, the second from the moment `AddMultiClass` gives the class); the
  other two members' portraits beside it choose theirs (the pages only: the sim
  moves one character a player, so a companion's equipment and levels
  wait). As in KOTOR 2, its fifth tab is the party and the messages open
  from the journal. The HUD shows the companions' portraits and bars,
  and KOTOR's stealth toggle (`TB_STEALTH`) lit while the character is in
  stealth mode (X). Mines are laid from the action bar or the power wheel.
- In a session of more than one seat each player's portrait on the HUD
  carries a busy icon at its top right, half the portrait's width, for
  what that player is in (`Snapshot::busy`): asking the host in (`lbl_iquest`, with a "!" drawn as text on
  the host's screen), pazaak (`pcards_pos_x`), a store (`lbl_icredits`),
  a conversation (`gui_mp_talkd`), the first that holds in that order;
  none while the player is free (in none of these), watches or is down
  (`ui::screens::hud::busy_marks`; the dump's `hud.busy`). A guest's HUD
  lists only its own body and its followers, so the other players' icons
  show on the host's. A click on a companion's pazaak icon (while the
  pointer is free) watches its player's match (`hud::watch_at`,
  `Action::Watch`), where a click on the portrait beside it would
  make it lead; both name the member by its body (`MemberView::id`).
- The inventory's and the store's filters sort items by kind
  (`vm::ItemKind`, from the template). An item row shows its icon beside
  its name in KOTOR 2's own frame (`uibit_eqp_itm1`, the frame its equip
  screen draws round an item's icon), tinted as the row's border is: lit
  with the row, warmer under the pointer, red where refused. Where the
  layout's art lacks that frame, the icon stands in a square drawn as the
  row's border. A stack stands in the frame KOTOR 2 draws with a dark box
  at its bottom right for the count (`uibit_eqp_itm2`, and
  `uibit_eqp_itm3` with a wider box for three digits), its count written
  in the middle of the box.
- The rows of the item lists are seven ninths as tall as their layout
  gives them (`screens::fit_item_rows`). This covers the Equip and
  Inventory pages, the store, the container, the upgrade screens and the
  workbench. KOTOR 2 draws its save rows at about five ninths of the
  height kjk's layout gives them, which made item rows too short, and the
  full height looked too tall, so the share is halfway between. It has not
  been measured on an item list. The icon beside each row's words is as
  tall as its row, so it shrinks with it. A KOTOR 1 item row
  (`ProtoItem`) keeps its height. The save list's rows keep the height
  their layout gives them.
- The main menu shows KOTOR 1's logo (KOTOR 2's own in a KOTOR 2
  campaign). The loading screen is the campaign's own layout, so it shows
  the campaign's own logo.
- The mouse cursor is KOTOR's own arrow, from the game whose menus show
  (`game::view_mods::show_cursor`). KOTOR 1's arrow is blue and KOTOR 2's
  is teal. While the left or the right mouse button is held, the arrow's
  pressed form shows, whose ring glows. Both games draw these two cursors
  from their Windows executable, and so does kjk
  (`fmt_odyssey::exe_cursor`). The arrow is the executable's cursor group
  1, and the pressed arrow is group 2. An install without an executable,
  such as a port to macOS or Linux, shows the textures `gui_mp_defaultu`
  and `gui_mp_defaultd` instead. A view mod that frees the cursor may name
  another of KOTOR's cursors, a texture. When a cursor is not found, the
  system's arrow shows.
- Using the controller hides the pointer wherever it is free (menus,
  conversations, the minigame, a view mod's free cursor): the pad taking
  the device (`pad::Actions::device`, `ViewModel::pad_playing`) hides it,
  left ungrabbed (`sim_host::pad_hides_pointer`). The mouse moved more
  than a few counts in all (`pad::POINTER_TAKES`, so a resting hand or a
  knocked desk does not count), clicked or wheeled takes the device back
  (`pad::pointer_used`), and the pointer shows again where it was, its
  arrow as the moment wants it. While hidden, the screens take no pointer
  (`ui_view::pointer_hidden`): no hover under it, the focus staying where
  the pad put it. The rule runs after every owner has set the cursor for
  the frame, so a menu or a conversation the pad opens never shows it.
  ReShade's overlay still shows the pointer; photo mode keeps its own
  rule; a held pointer (play, a view mod's held cursor) is hidden as
  before, and the mouse's motion there turns the view without taking the
  device. Probes: the sim group "pad pointer".
- On the main menu, Up and Down go round at the ends of the buttons. Up
  on Solo moves the focus to Exit, and Down on Exit moves it to Solo
  (`Screen::focus_wraps`). A screen that goes round so moves the focus
  round only when nothing takes it that way, by the layout's links or by
  the controls' places.
- The main menu is in the game played last (`game::menu_figure`): the
  newer of the newest save (one's own or a copy of a host's) and the note
  every machine keeps beside the saves of the module it last played, how
  its game was won, and how many times KOTOR 2 has been completed
  (`played.json`, `saves::Played`), so a guest who never saves is kept up
  to date too. A KOTOR 1 game's menu is in KOTOR 1's colours with Malak
  (`mainmenu`); a KOTOR 2 game's in its own with the story's Sith Lord,
  as KOTOR 2 picks him from its global `GBL_MAIN_SITH_LORD` (the newest
  save's: its story, else its world): Sion (`mainmenu01`; `001EBO` and
  `101PER` set 0), `mainmenu02` (1; TSLRCM replaces it with Nihilus and
  the dancing Twi'leks and sets 1 in `k_align_movie` once
  `GBL_GAME_COMPLETE > 2`), Nihilus (`mainmenu03`; meeting Visas sets 2
  when `GBL_GAME_COMPLETE <= 2`), Kreia (`mainmenu04`; `262TEL` `atrend3`
  sets 3 for light or neutral), the player's own dark-side character
  standing in the dark side's stance on the empty stage (`mainmenu05`;
  `262TEL` `atrend3` sets 4 for dark side), and `mainmenu06` (5; vanilla's
  `k_align_movie` sets 5 once `GBL_GAME_COMPLETE > 2`). After a game
  won, the player's own character stands there after a dark-side end,
  and Kreia after a light-side one. New KOTOR 2 games seed
  `GBL_GAME_COMPLETE` from `played.json`'s `tsl_completed` (matching
  `GameCompleted` in `swkotor2.ini`). The model's smoke and mist play
  and its lights light it, its ambient-only lights as the view's ambient;
  seen from its `camerahook` through the 3D screens' lens (`STAGE_FOV`
  top to bottom) at the layout's scale, its view reaching the window's
  sides (`ControlState::wide`). `KJK_MENU_FIGURE=<model>` stands a model
  there whatever the saves say.
- 3D views (`game::gui_scene`): a screen names one per control
  (`ui::vm::SceneView`: the main menu's turning model, the character
  page's party member, class select's six figures, the upgrade bench's
  weapon); the game draws its models into an image the control's size
  on a layer of their own, and the control's quad shows it.
- The character page stands the member on the sheet's stage
  (`charrec_light`, as reone's character menu does: at the root, facing the
  stage's `camerahook`), its body and head but no weapons, both playing its
  side's clip (`good`, `neutral`, `evil`: light from 70, dark to 30). The
  camera is K1's executable's: level at the stage's hook, raised by the
  figure's own `camerahook` (a human's 1.63 m, so the view's middle is at
  0.9 m), seeing 22.726° top to bottom; T3-M4, HK-47 and Zaalbar have hooks
  of their own on the stage (`camerahookt`, `camerahookh`, `camerahookz`),
  picked by tag. The stage's lights, as the pose sets them, light the figure with
  no ambient (the key light's 50× strength kept to full, its hue kept: an
  assumption). A 3D view's image is drawn texel for texel (`ui.wgsl`).
  Behind it the stage's
  emitters (`game::emitter_view`, `asset_odyssey::emitter`) in the pose
  of its alignment: the model's clips `evil`, `align1`..`align19` and `good`,
  one each 5 points, set the emitters' birth rates and colours, from red
  fog and sparks through grey cloud to blue gas, light shafts and stars.
  `lighten` particles add by alpha; `normal` ones blend. The slider
  (`SLD_ALIGN`, tall) shows the same alignment, light at the top. Not yet:
  KOTOR 2's Mastery line (K1 has no mastery bonuses). `kjk play --alignment N` starts the
  player at N.
- A character's face, bare body and portrait darken as it falls to the
  dark side, in the steps both executables use
  (`game::alignment_look`, `rules::combat::sheet::DARK_LOOKS`). Its head
  takes the next `heads.2da` column (`headtexe` to `headtexvvve`) at an
  alignment of 40, 30, 20 and 10, and its portrait the next
  `portraits.2da` column (`baseresrefe` to `baseresrefvvve`). Without
  armour its body takes `appearance.2da`'s `texaevil` at 30 in KOTOR and
  at 40 in KOTOR 2. KOTOR 2 also reads `texbevil`, `texievil` and
  `texlevil` for armoured bodies of those letters, and `texmevil` for a
  body of letter `n`, a column its table does not have. KOTOR 2 draws a
  head with no dark texture in its `alttexture`. A character whose step
  changes is dressed again, as when its armour changes (`made::guise`,
  `wardrobe`). The HUD, the character sheet and the party selection show
  the portrait of its step.
- Character creation shows the character being made (`SceneView::Made`,
  reone's character generation and portrait selection): the body its
  portrait gives its class, in plain clothes, turned to the camera, on
  `cgbody_light` seen from its `camerahook` 1.1 high each way (`maincg`'s
  `MODEL_LBL`), and its head on `cghead_light` from `camerahookm` or
  `camerahookf` 0.2 high, the body lowered by its own `camerahook`'s
  height (`portcust`'s `LBL_HEAD`); lit by the stage's lights.
- Recommended works at a level up as at creation, for the player and for
  every companion, from the class of the level being taken. On the skills
  page it starts over from the character's own ranks and buys ranks in the
  class's recommended order (`skills.2da`'s `<table>_reco`), each as high
  as the points go before the next. On the abilities page it puts the
  level's point into the class's primary ability (`classes.2da`'s
  `primaryabil`). On the feats and powers pages it picks as at creation.
- Feats and powers are picked at creation (`ftchrgen`) and at a level up
  (`ftchrgen`, `pwrlvlup`) from what the level may pick
  (`vm::PicksView`, the sim's `Classes::picks`). Feats are KOTOR's chart
  (`Classes::chart`): a row a chain, a feat needing no other
  (`prereqfeat1` blank), the feat needing only it and the one needing it
  and that one, joined by arrows, KOTOR 2's feat flow (`paint::flow`: 44
  pixels a row, `uibit_abi_back` 40 square tinted had / picked / open /
  red for not open, the icon 32 square over it, faint until had or
  picked, no arrow into one not open). The pointer chooses the feat it is
  over, the keys move along a row and between rows; the chosen one pulses
  and is named over its description (`LBL_NAME`). Add picks or drops the
  chosen feat (one the level offers), Recommended takes the first it may.
  Powers are KOTOR's chart drawn the same way (`pwrlvlup`,
  `Classes::power_chart`): a row a chain over the powers the class may
  ever pick and those known, a power needing none, the power needing only
  it and the one needing it and that one (`spells.2da` `prerequisites`,
  `23_27`: Push, Whirlwind, Wave); a power needing one with no row of its
  own (TSL's Crush Opposition IV) begins a row. The chosen one is named
  (`LBL_POWER`) over its description; Select picks or drops it. What is
  left unpicked is the game's (the host completes it). A level that offers
  none skips its step. Not yet: KOTOR's open feats counting this level's
  picks (Improved Flurry after Flurry picked at the same level), its
  separate bonus-feat pass.
- A stack's count is drawn on its item's square as both games do
  (`fnt_d16x16`, the square's bottom right). The container lists alike
  stackable items as one stack (as KOTOR's containers merge them, up to
  `baseitems.2da`'s `stacking`). Both games take or give a whole stack
  at once. kjk asks how many first, in its own number box
  (`screens::container::HowMany`, drawn on KOTOR 2's pazaak wager box):
  activating a stack of more than one, in the contents or in the give
  mode, opens it. Less and more (or Left and Right) change the number by
  one. When taking, the number starts at the whole stack, so OK takes what
  the original game takes. When giving, it starts at one. OK moves that
  many (`Action::Take` and `Action::Put` with a count, the stack split
  where only part of it moves), and Cancel or Back moves nothing.
- The party bar, the pages and the HUD show a player's name and portrait
  from its persona (the host's, for a guest).
- `kjk gui render k1 <layout> --skinned` draws what the game's screen
  draws. `kjk gui screen <game> <screen> --step "press TAG" --step "type
  TEXT"` opens a screen as play does on that game's own data (character
  creation's choices from its tables), takes the steps and draws its
  layers to one PNG (the 3D views stay blank): `kjk gui screen tsl
  chargen:solo --step "press BTN_SEL3" --step "press QUICK_CHAR_BTN"`.
- TSL's character creation (the same screen, its own layouts and tables):
  Jedi Consular, Sentinel and Guardian (`classes.2da` rows 4, 5, 3), the
  men's then the women's mirrored, taglines 48031 to 48033. A portrait's
  body by class, as TSL's picker takes it: a Guardian's (and K1's
  soldier's) `appearance_l`, a Consular's (K1's scoundrel's)
  `appearance_s`, any other's `appearancenumber`. Scores as K1's (30
  points from 8, 18 at most, a raise 1 to 3). Skill points are the
  class's and the INT modifier whole (`rules::skill_points`, where TSL's
  tables already halve `skillpointbase` and K1 halves only `skillpointbase`
  at level 1 before adding the INT modifier, times 4:
  `Classes::whole_skill_points`). The first level's feat picks
  (`featgain.2da`) and granted feats as K1's; no powers: neither game's
  creation has a power step, and TSL saves its character knowing none
  (its Jedi first level would pick two). A new game sets `G_PC_LEVEL` to
  the level and `G_PC_Align_Val` to the alignment where the campaign
  declares them (TSL's globals, `SimWorld::create`). `kjk play --stage
  001ebo --made guardian:po_pmha01:NAME` (also `consular`, `sentinel`)
  starts TSL's prologue as such a character; `kjk sim probes --only
  creation` checks each class of both games against the tables. `kjk play`
  on a TSL module opens the screens on TSL's data (its tables, talk table
  and items: `runtime::open_screens`).
- The menu's New Game, both games installed, asks which story it begins
  (`screens::campaign`, `campaign:<then>`): the message box (`confirm`),
  "Select game", its two buttons widened to the
  question, KOTOR and The Sith Lords [verify: the owner's look]. One game
  installed, it begins that one unasked. The game picked moves the
  screens to its data (`Intent::Campaign`, `runtime::set_campaign`,
  `GuiAssets::set_campaign`: tables, talk table, items, the campaign's art;
  the skin stays) and opens its character creation (`chargen:solo:tsl`,
  `chargen:host:<seats>:<port>:tsl`); the session intent carries it
  (`SessionIntent::Solo`, `Host` `campaign`; none, as a save's, is K1's),
  and the session starts in its first module (`new_game_module`: TSL's
  `001ebo`) as the character made, as `kjk play --made` does. Its creation
  backed out of puts the screens on K1's data again. Any session
  installed moves the screens to its module's game (`session_flow::
  install`): a TSL save loaded from the menu, a TSL host joined. The menu
  itself is K1's (TSL's when K1 is not installed).
- TSL's workbench (`workbench`, `screens::workbench`, the `component`
  layout; `docs/WORLD-STATE.md`, "Item creation"): opened by a script's
  `ShowUpgradeScreen` with item creation, directly when upgrading is
  disabled (the prologue's garage), else from the upgrade bench's Create
  Items. One list at a time: what the table lists for the maker by tab
  (Armor, Ranged, Melee, Lightsaber, Other; it opens on Other, as TSL's
  does), those its skill does not reach greyed; View Breakdown Items, what
  the party carries that the bench breaks down, all or by kind
  (`filter::BREAKDOWN`). The chosen item's description, the skill asked
  with the maker's total (with what it wears and what runs on it,
  `effects::sheet_now`), its price or what it yields, the party's
  components, how many it carries; Create Item makes or breaks down
  (`GameAction::Breakdown`, `Create`), the host's line telling a refusal,
  its sound (`gui_invadd`, `gui_invdrop`) the host's. Its close button
  reads Back where upgrading may be chosen, else Close. TSL's lab station
  (`chemical`, the same screen on the `chemical` layout,
  `ShowChemicalUpgradeScreen`): the tabs Health, Stimulants, Mines and
  Grenades (`chemicalcreate.2da` groups 0 to 3, as TSL's screen binds its
  buttons), opened on Health; its breakdown list unfiltered; chemicals for
  components. `kjk gui screen tsl workbench` (`chemical`) draws them for a
  stand-in maker; `kjk sim probes --only "tsl workbench"` opens the
  prologue's bench with its own script and makes the tutorial's repair
  kit. The same probes open the Ebon Hawk's bench while Bao-Dur leads
  the party, and he makes the upgrade `u_r_targ_01`, which only
  his skills reach. The bench's maker is the character the player
  controls, because TSL's panel reads `GetPlayerCreature()`. While the
  bench's conversation runs, the maker is the player's body that uses
  the conversation. Otherwise, when a guest's companion used the bench,
  the maker is that companion. Otherwise the maker is the body the first
  player acts through, which is the companion leading, while one leads. The
  maker is not the main character that the benches' scripts pass. UI
  probe `bench_screens`. Item names leave out TSL's sort keys in braces
  (`{cr 02}Crystal, Rubat`, `fmt_odyssey::tlk::unbraced`, as
  conversations' lines do; UI probe `item_names_unbraced`), and so do
  objects' names wherever a screen shows one (the target label, a
  speaker, a container, the message log; `ui::strings::name`): a
  designer's note such as TSL's "Lift Controls{to 002EBO}" stays in
  `GetName`, as TSL's Mac executable strips it only as its screens set
  the text (the target menu's name label among them). While breaking
  down, the title, Accept, the button to the other list and the price's
  label read "Breakdown Inventory Items", "Breakdown Item", "View
  Createable Items" and "Component Value" ("Chemical Value" at the lab
  station), as TSL's executable names them for its breakdown list. Not
  yet: the executable's confirmations.
- Labels whose words KOTOR 2's own code sets, in place of the layout's
  stand-in words, are given as KOTOR 2's lines (`tab::skin_line`), read
  from KOTOR 2's talk table whatever the campaign. The campaign's talk
  table may hold another line at the same number: K1's line 32132 is
  "Buy", KOTOR 2's "Buying Items". They are the skills page's row names,
  the store's and the workbench's labels for each list, the level-up
  title, the party screen's Add and Remove, the container's give mode
  and the equip page's slot name.

The co-op lobby (`screens::lobby`) is kjk's own screen, and a deliberate
deviation from KOTOR 2, which has no lobby. It opens after the host picks a
save on the Host screen, and when a guest joins. It is made from KOTOR 2's
party selection layout (`partyselect_p`), whose pieces are moved and copied:
the Players and Game panels and the description strip are copies of the
panel behind the companion's name, the player portraits are copies of the
companion portraits, and the saber rules, collision and "Show chosen
replies" rows are copies of the Add button. The companions keep the layout's own portraits, set in one
row with the main character. The row holds up to twelve companions and the
main character. Every piece is KOTOR 2's own art. A companion the story
took away shows the layout's "no companion" art in place of the portrait,
as KOTOR 2's party selection shows one who is not available. The player
slots are the screen's main part, with larger portraits than the
companions' row. The pointer over a control selects it, and
the description strip says what choosing it does. The keyboard and the pad
reach every control. Back leaves the lobby, as Leave does.

Screens: main menu (Solo, Host, Join, Options, Exit); new or load (a new
game or a save: its area, when, its module's loading image; alone, Delete);
save and load in game (from the options, as KOTOR's: a click points at a
save, a double click, Enter or Save acts on it; an old save's overwriting
is confirmed (`confirm`), then the name is typed in KOTOR's `savename` box,
the area's offered for a new save, the old one's over it; a save made says
"Game saved" at the right edge under the menu buttons, F5's too, and a refused
F5 says why there; loading during play, alone, loads in place behind the
loading screen as KOTOR does (the reload the party's fall makes,
`sim_host::ReloadRequest`); quitting to the main menu starts the program
again on the menu, the logos not played again: `--back-to-menu`); character creation (class, quick or custom,
portrait, 30-point abilities, skills, feats, name; the character made is
the first seat's player, `docs/WORLD-STATE.md`, "The player character");
loading (a session's start and
every module installed); message; options and
key mapping; in game the tabs (equip, inventory, character, abilities,
messages, journal, map, options), party, container, store, upgrade bench,
level-up, script message box, the fall, the galaxy map, the credits,
pazaak's wager, side deck and table. The upgrade bench lists what the
party carries and wears that takes upgrades (weapons by kind, body armour:
`ItemFacts::upgrades`, a lightsaber's colour crystal), each with its slots
(`UpgradeItem::slots`: a lightsaber's colour crystal, then one slot for
each kind it takes, two for its power crystals; the item's icon shows in
each). The bench works on a copy, as TSL's: a slot chosen lists an empty
row (taking out what is in it; not for a colour crystal, which stays
until another takes its place), what is in it, the part it held when the
bench opened if the visit took that part out (KOTOR 2's executable puts a
part taken out back in the party's inventory at once, so the list offers
it again), then what the party
carries that fits it and no other slot of the visit takes (`LB_ITEMS`,
from its top; one of an upgrade level above the item's greyed, refused
with the game's message box 116713); a row chosen changes the copy and
shows the slots again. Assemble sends the visit's changes together
(`GameAction::Assemble` → `Action::Assemble`, wire 41) and goes back to
the list; Back throws them away. UI probe `script_screens`.

What the bench tells follows KOTOR 2's executable. Its description box
shows the copy's description: the "Cannot Equip" lines, the item's stats
with the visit's changes, then its text ("No Description Set", strref
32172, when it has none). So a part put in shows its effect before
Assemble. KOTOR 1's parts bring the item's own stats of their
`upgrade.2da` row; TSL's parts add their own stats. While a slot's list
shows, the row the pointer or the keys are on describes its part instead,
and the empty row describes nothing. The slot the focus last came to is
named under the slots (`LBL_SLOTNAME`): by the part in it, else by the
slot's kind. Beneath it (`LBL_PROPERTY`) are that part's stats. An empty
slot of a weapon or armour shows there the item's stats that a part would
bring. An empty slot shows the picture of its kind. The slot names and
pictures are each executable's own table (`character::TSL_SLOTS`,
`K1_SLOTS`), with each game's strrefs. The item list's description tells
of the row the pointer or the keys are on. The bench's descriptions leave
out the rulebook's paragraphs, as KOTOR 2's show only the item's stats and
text. The bench's sounds are the controls' own. The back key clicks
before it closes a list or the screen, and neither bench screen is heard
opening or closing, as KOTOR 2's upgrade screens have no sound of their
own. A colour crystal chosen on a visit changes the saber's template, and
its description shows the change only after Assemble. UI probe
`upgrade_tells`. A script's
`ShowUpgradeScreen(item)` opens the bench on that item's slots. Both
screens hold their item by id (`upgrade:<id>`), as the list is rebuilt
from the goods each frame and another seat's trade may reorder it; an
item gone leaves the slots empty. The
recoloured saber is drawn by its own template (`weapons::sheet_models`:
the worn item's `ModelVariation`).

The bench names who has each item equipped. This is kjk's own addition,
and neither game does it. A player asked for it on 20 December 2026,
because they keep every lightsaber they find and could not tell which one
each companion holds. When a party member has an item equipped in one of
their slots, the second weapon set included, the item's row in the list
shows the member's name in parentheses after the item's name, as in
"Lightsaber (Visas Marr)". The slot screen's title shows the same words.
The name is the one the party screens show for that member. An item in
the party's inventory, an item that a member holds without having it
equipped, and an item whose wearer has no name show the item's name
alone. On a base such as the Ebon Hawk, the bench also lists the items of
the companions who wait there, so their items show their names too
(`character::upgrades`, `UpgradeItem::worn_by` and `UpgradeItem::label`).
UI probe `upgrade_wearer`.

Party selection (`party`, KOTOR 2's `partyselect_p`, `game::script_screens`)
is KOTOR's over the party table the host tells (`vm::PartySelectionView`,
`docs/WORLD-STATE.md`, "The selection screen"): each available companion's
portrait on its button (`portraits.2da` by its template's `PortraitId`; K1's
nine slots, KOTOR 2's twelve), the others not available. As KOTOR's
executable sets it up, a screen whose script forces companions in opens
with those alone picked, and any other opens with the party as it stands,
framed in KOTOR's green. A button chooses its companion (its name beneath
the view); Add or Remove picks or drops it, two at most. Add or Remove on
a companion that may not move opens a message box in the game's words: a
forced one must stay, and one the player may not pick can neither join
nor leave. The count is how many may still be picked. A script's screen:
Done sends the picks (`ChooseParty`). Back or Escape backs out with the
party unchanged when the script allowed it (TSL's `nAllowCancel`), and
otherwise a message box says the party must be accepted. The screen opened
in play (P, the bar's party tab) asks the host for the table (`ShowParty`).
In both games it changes the party (Done sends the picks, Back keeps the
party). Where the game refuses, Add or Remove shows the game's own line
for the reason. KOTOR 2 refuses in an unescapable area, in combat, and
while someone is unconscious. KOTOR 1 refuses in an unescapable area,
while a party member stands far from the leader, and while an enemy sees
one of the party, as its map page's Party Selection button does. For a
co-op guest the screen only shows the table and Add is greyed. The chosen companion stands in the 3D view (`LBL_3D`) as KOTOR
shows the creature the table keeps (its `AVAILNPCn` state): its
`appearance.2da` body dressed by the item in its body slot, as the world
dresses a creature (`creature::resolve_appearance`) — what it wears now
(the table's `worn`), else what its template starts with. Not yet: its
level. KOTOR 2's last two slots stand in for two others, as its executable
has them: Hanharr's (10) takes the place of Mira's (7), and the Disciple's
(11) the place of the Handmaiden's (4). Only one slot of each pair shows:
the stand-in's while that companion is available, the other one otherwise.

Every 3D creature view on the screens (both games' layouts have three:
the character sheet's `LBL_3DCHAR`, class selection's `3D_MODELn`, the
party selection's `LBL_3D`; no equipment, inventory, store or level-up
layout has one) dresses its body by that rule: the sheet shows the member's
body as the scene drew it, character creation the body in the clothes a
new character wears (`g_a_clothes01`).

The store (`store`, `game::merchant`) is KOTOR's: one list at a time,
the store's stock to buy or (Show Sell List) what the party carries to
sell, each at the store's price (`docs/WORLD-STATE.md`, Stores); the
chosen item's price, count (none for one that never runs out) and
description, and the party's credits. Accept, or a double click on a
row, buys or sells one (greyed when the store does not trade so); Close or
Back leaves the store. Its title, Accept, the button to the other list
and the price's label read "Buying Items", "Buy Item", "Show Sell List"
and "Item Cost" while buying, and "Selling Items", "Sell Item", "Show Buy
List" and "Item Value" while selling, as TSL's executable names them. It opens and fills from the snapshot's goods
while this player trades with the store, and closes when the trade ends.
K1's executable's checks (its store screen's buy and sell handlers): an
item dearer than the credits is not bought, "You do not have enough
credits to purchase this item." (41950); one costing more than 50 credits
a level of the party's leader asks first, "This item costs more than
<CUSTOM0> credits. Do you still wish to buy?" (42020, `confirm`, OK and
Cancel); one worth more than that, at most 250, asks before it is sold
(41985). A purchase sounds `Inventory_Add`, a sale `Inventory_Drop`. UI
probes `store_double_click`, `script_screens`.

**Double clicks, one rule** (`Screen::primary`): a double click on a list's
row presses the screen's button for that row, the row chosen by its first
click, unless the button is greyed: the store's Buy/Sell, the inventory's
Use Item, the equip page's Equip (a worn slot's double click takes it
off), the saves' Save/Load and Start, the workbench's Create/Breakdown,
the upgrade bench's Upgrade Items. Lists whose click already acts (the
container's rows take, a conversation's or terminal's replies answer, the
key mapping's rows) and the feats and powers (`double` toggles) need none.
K1 itself acts on one click (its list rows are buttons, a click on one
buys, loads or takes); a click here points at a row and the double click
acts, the owner's rule (UI streamlining). The console's `ui double LIST
ROW` double-clicks a row (from 0) as the pointer does.

**Check boxes and the options' descriptions** (`paint::check_mark`,
`screens::options::Help`): a check box's mark (`uibit_checkbxon`, a pill
on a square) is drawn at the row's left, half the row tall and three
quarters as wide, in the row's words' colour, as KOTOR 2 at 1280 × 1024
draws it (`context/artifacts/2026-11-09-k2-menu-refs/`); stretched over
the row it was a wide ring. A border with no edges or corners is its
fill alone, whatever its dimension (KOTOR 2's minus arrows declare 32 on
a 28 button). Each options page's `LB_DESC` tells the focused control:
KOTOR 2's own talk-table entry where the setting is KOTOR 2's, ours
(`strings::*_HELP`) where it is not (anti-aliasing's steps, the
controller's, autosave on each area).

**Controls' sounds** (`ui::intent::GuiSound`, `game::ui_sounds`): K1's
controls are made with `guisounds.2da`'s `Clicked_Default` (`gui_click`)
for a click and `Entered_Default` (`gui_scroll`) for the focus coming to
them (a check box clicks `Checkbox_Check`); each list row is a button of
its own there. So here: a button's or a row's click, Enter, or the
console's press clicks; the focus moving to a control, or a list's cursor
to another row, enters (not a screen's first focus as it opens). The first
in-game screen over the world opened sounds `Fullscreen_Panel_Added`
(`gui_open`), the last closed `…_Removed` (`gui_close`); not the loading
screen (`Screen::quiet`). UI probe `control_sounds`.

The galaxy map (`galaxymap`, `game::script_screens`), which a script
shows (`ShowGalaxyMap`, `docs/WORLD-STATE.md`): KOTOR 1's own layout and
art, not KOTOR 2's, whose buttons are KOTOR 2's planets (`skin::OWN`).
The planets the scripts made available stand on their buttons
(`planetary.2da`'s `guitag`; the rest hidden), those not selectable
greyed. Each button shows its row's `icon` in place of the layout's
picture, as both games do. A mod's table may name any control of a mod's
layout as a planet's button, not only those whose tags start with
`LBL_Planet_`. It opens on the planet the script named (where the party is):
chosen, its name and description (`planetary.2da`: a strref's text, or
the cell as written where it is no number, which is how a mod names a
planet of its own, `GuiAssets::cell_text_or_written`), and its model
turning in the 3D view (`planetary.2da`'s `model`, seen from its
`camerahook`, lit by its own aurora light). A selectable planet pressed is
chosen; Accept travels there (`GameAction::Travel` → `Action::Travel`);
Back closes the map. Every player sees it; only the host's Accept travels
(a guest's map has none, and closes when the module goes).

The credits (`credits`, KOTOR 2's `credits_p`, skinned), which a script
starts (`StartCreditSequence`: K1's ending): each `credits.2da` row's
block of names rises through the list on black (`ListView::roll`, 40
layout pixels a second [verify]), the music `credits` looping, then the
main menu; Back goes there at once. The game's end (`EndGame(FALSE)`)
after credits or a credits-rolling ending movie goes to the main menu
once credits finish, and notes the game won beside the saves with each
player's own character as it ended (`played.json`); without credits, it
is lost (the fall's box below). Both wait for the movies before them.
With its death screen (`EndGame(TRUE)`) the game is lost too.

Pazaak (`pazaak_wager`, `pazaak_setup`, `pazaak_game`;
`game::pazaak_view`, `docs/PAZAAK.md`) is KOTOR's three screens over
the match the snapshot carries (`sim::pazaak::Match`): the view opens the
one for the match's stage (`pazaakwager`, `pazaaksetup`, `pazaakgame`;
TSL's `_p` skinned) and closes them at its end; a script's `PlayPazaak`
notice opens nothing itself, as with the store. Each seat sees the match
it plays (`Snapshot::pazaak_of`), so two players can sit at two
tables at once; the others play on. A player watching another's match
(`Snapshot::watching`) sees its table read-only whatever its stage:
the player's hand as the player sees it, "Watching Carth" in place of the
player's name (shortened to fit, `ControlState::shorter`), a wager or a
side deck being chosen in words over the hand, a result in the third
person ("Carth won the set."), the play buttons faded and nothing sent,
Leave (its key named) on TSL's Forfeit button, and the Leave key ("Leave
a conversation", L) leaving too (`Action::Watch` with no player); no
tutorial pages. A paused match's screens and its tutorial pages close on
its player's screen and come back at its stage (`docs/PAZAAK.md`); a
watcher keeps the table, Leave live, and is told why in the same words'
place ("Carth is away.", "Carth is hurt."). The cards are drawn in
the campaign's own art over the layout's (K1's `lbl_card*`: the main
deck's yellow, + blue, − red, ± either way as its sign is chosen), their
words on the label over each; a set won lights a score mark
(`lbl_winmark02`); the turn lights show whose turn. A set's and the
match's result (32334–32338) are the message box while the match holds
them; tutorial mode opens the tutorial's pages (38627–38649) as the side
deck and the table first show. The wager steps by one (Left, Right); the
side deck adds a card offered by a click (the count under it falls) and
takes a chosen one back; at the table a hand card plays with a click or
1–4, Flip (F1–F4) turns its sign first, End Turn E, Stand S; Back quits
before the match and does nothing at the table (K1 has no way out; TSL's
Forfeit does).

A cinematic conversation (`dialog`, `game::dialogue_view`) is
KOTOR's conversation screen, drawn under the screens and not one of them
(`docs/DIALOGUE.md`): the line in the bottom bar while it plays, in the
top bar with the replies below on the player's turn. A seat sees the
conversation its body stands in, else a party one; a watching seat the
one holding the member it follows (`dialogue_view::shown`). In a session
of more than one seat:

- **The dialog's Leave row** ("Leave (L)", naming the bound key; key
  mapping "Leave a conversation", L by default, the saber style key's
  default too: it leaves only in a conversation) stands under the replies
  while the player may leave (`Snapshot::may_leave`): in its own conversation or one it
  joined, and in a party one only as its listener (the host leading
  through a companion too: its character is that listener); faded while
  the conversation is locked (a game's cutscene too). A click on the row,
  or the key at any time in the conversation, sends `Pick::Leave`. One
  player alone has no row, as before, nor has a host whose guests only
  watch: the row shows while more than one seat plays a body, as the sim
  allows a Leave (`Snapshot::together`).
- **The story's replies** are drawn faded where the seat's player does
  not take them (`Snapshot::takes_story`: the host takes them, through
  whichever body it acts). A guest's click on one sends the reply where
  the sim asks the host in (`Snapshot::asks_host`: its own conversation,
  no player's character in it), else points at it.
- **The host's request card** (`ui::screens::dialog::Card`, its own
  layer over the conversation's screen and the HUD, under the screens):
  while a guest asks the host in, each "Carth asks you to join:
  Garouk", then "Y: accept   N: end" in the highlight colour, the bound
  keys named (key mapping "Accept a join request" Y, "End a join
  request" N). On a controller the answers are on Ready's and Quick
  save's chords wherever they are bound (`pad::ANSWERED_BY`; LB with
  Select accepts and LB with Start declines by default), and the card
  shows those chords' glyphs. While a request asks and its answer would
  go through, the chord answers and does nothing else; otherwise it is
  Ready or Quick save. With Ready or Quick save unbound, that answer has
  no chord on the controller, and the card names its key instead. The
  controller's lists show no rows of their own for the answers. A guest at a computer needs the host for one reply only,
  so its card reads "Carth asks you to approve a choice: Terminal", then
  "Y: approve   N: decline". It stands in the top bar's bottom right
  corner while the
  host walks, under the top bar while the host talks, never wider than
  half the replies, on a black backing. The keys answer the first
  guest asking (`Action::Request`) while no screen is open; while an
  exit's ready check is up, the host is down, the party fights, or the
  host stands in another locked conversation (the sim drops an answer
  then), they wait and the card says so ("Answer after the ready check",
  "Answer once you stand", "Answer after the fight", "Answer once your
  conversation ends"; `Snapshot::request_wait`): Y and N are also the
  ready and follow keys by default, so a ready check's Y readies and a
  watching guest's N follows; the host's Y and N answer a request only
  while its card is up and nothing keeps it waiting.

A computer's conversation (`computer`, `game::terminal`) is KOTOR's
computer screen over the world: the line in the upper screen, the replies
numbered below (each row as tall as its words, the pointer finding rows
so, the highlighted one kept in view), and what the scripts price with:
the first seat's Computer Use and Repair ranks with effects and the stack
of spikes and of parts they find. A row (pointer, Up and Down, Enter) or
the digit of an offered reply answers; with none offered, Enter ends the
line (`Intent::Answer`, into the command as the cinematic screen's; a
`--moves` run's `ui nav` answers too). In co-op the same Leave row stands
under the replies, and its key leaves without reaching play
(`Intent::Leave`; `swallow`). Each line starts its rows over. It
opens and closes with the conversation (the screens over it stay), steps
aside for a camera feed (a line with a camera while it plays, one with
no text until the next line), and the
cinematic overlay keeps only the voice. A message longer than its box is
cut.

Real time: in a game others can join, nothing pauses. The character idles
under a screen and can be hurt; death closes every screen. A game played
alone holds the world while any menu is open, except a computer's screen
and pazaak (`sim_host::menu_holds_world`). One exception keeps the scripts as the
games run them: both games pause while their upgrade bench is up, so a
script that shows the bench and then delays code (`DelayCommand`) means
that code to run after the bench. The code that script delays from then
on waits until the first seat closes the bench (`Action::ScreenClosed`),
and then runs as long after the close as it asked. A mod's workbench takes
back the crystals left over in this way, once the player has fitted one.

Actions: a screen's `GameAction` becomes a `sim::action::Action` sent to
the host (reliable message 7) and applied in the step. What the host tells
one player is a `sim::notice::Notice`: words (message 10) or a screen a
script opened (`OpenStore`, `ShowLevelUpGUI`…, message 11).

Running and checking:

- `kjk` opens the main menu; `kjk play` starts in game. Esc, I, J, M, P, K
  open screens. `kjk play --gold N` starts the party with N credits,
  `--item TEMPLATE=N` with items, `--skill computer=8` sets a rank.
- The key map's "Equipment", "Character" and "Messages" rows open those
  pages of the in-game menu, as I opens the inventory. They have no key
  and no chord until the player binds one. While the menu is open, a
  page's key turns the menu to that page, and pressing it on its own page
  closes the menu.
- "Hide interface" in the key map hides the HUD, or shows it again. It has
  no key and no chord until the player binds one. A hidden HUD takes away
  the action bar, the party portraits, the minimap, the crosshair and its
  hit marks, the target block, the words floating over creatures (names,
  health bars and combat text), the area transition panel, the arena's
  panels and barks. The power wheel still shows while its key is held.
  Conversations, the status summary and a break's banner keep their own
  rules, and the key does nothing during a conversation. Opening any
  screen, such as the menu that Escape opens, shows the HUD again, so a
  player who forgets the key gets the HUD back. Headless runs press it
  with `ui hotkey hide_interface`, and `dump` writes `hud_hidden` in the
  `ui` fact.
- A game built on kjk that draws its own menu and its own play screens can
  choose which of kjk's in-game screens the player may open in play. It
  inserts the resource `game::ui_view::InGameScreens`, which has two
  fields.
  - `menu` says whether Escape (or a pad's Start), with no screen open,
    opens kjk's menu. It also covers the HUD's options button and the
    options tab on the bar at the top of kjk's in-game screens. When it is
    false, none of them opens the menu. Instead, each press of Escape or
    Start, and each click on the HUD's options button, sends the message
    `MenuKeyPressed` once, for the game to open its own menu. The click
    makes the HUD's click sound. A held Escape is one press, because the
    screens' input (`ui_input::gather`) ignores the operating system's
    repeats of Escape. That filter covers kjk's screens and the summary
    box. The console and photo mode read the keyboard themselves and do
    not go through it. Escape during a conversation sends the message
    too, so the game decides what Escape does there. A press of Escape or
    Start sends the message only when no screen is open. It sends nothing
    in photo mode, while the console is open, or during a movie or the
    startup splash. The HUD's options button stays shown, because its
    click asks for the game's menu.
  - kjk also sends `MenuKeyPressed` while the game's own menu is open,
    because kjk cannot see that menu. Escape and the HUD's options button
    send it the same way as before. A game should treat the message as a
    toggle, so a second press closes its menu.
  - `screens` is the set of `InGameScreen`s that may open: the inventory,
    equipment, character, messages, journal, map, party, abilities and
    action bar setup. A screen left out opens neither from its key nor
    from the HUD.
  - kjk writes the screens left out, and `options_in_game` when `menu` is
    false, to the view model's `shut_screens` list. The screen stack
    (`ui::screen::Stack::follow`) refuses every request from a screen to
    open or turn to a screen on that list. That covers the bar's tabs,
    the journal's Messages button and the abilities page's Action bar
    button. The bar hides the tab of a screen left out, and the bar's
    shoulder buttons (a pad's LB and RB) pass over it. The journal hides
    its Messages button when the messages are left out. The abilities
    page hides its Action bar button when the action bar setup is left
    out. Back on the action bar setup normally turns to the abilities
    page. When the abilities page is left out, Back closes the setup
    instead.
  - On the HUD, a menu button for a screen left out is hidden. The
    minimap and the leader's portrait stay shown, because they show the
    area and the leader. When their screen is left out, they do not light
    up under the pointer, make no sound, and open nothing. A button that a
    view mod makes with `@hud:open:<screen>` is different. It stays drawn
    and still lights up under the pointer, because kjk does not know which
    of a view mod's controls open a screen. Only its click follows the
    setting, and a click on it for a screen left out opens nothing and
    makes no sound. The decision for each HUD click is one function,
    `ui_view::hud_click`, which says whether the click opens a screen,
    asks for the game's menu, or does nothing.
  - A screen's key still closes the screen when the screen is open.
  - Without the resource, or with its default, every screen opens.
  - kjk does not clear the keys' presses. `pad::Actions` keeps the
    screens' keys while a screen, a movie or a conversation has the keys.
    A game that reads them must check for itself whether kjk's screens are
    open (`UiOpen`), a movie plays, or a conversation runs.
  - The setting does not cover the settings screens, the save and load
    screens, any other screen that a view mod opens with
    `@hud:open:<name>`, the console, conversations, loading screens, or
    a screen that a script or the game opens. `Stack::open`, which kjk
    calls itself, is not checked.
  - The Escape that skips a movie sends nothing, with or without the
    resource. This also changes kjk's own game. Before, the Escape that
    skipped a movie also reached play and opened kjk's menu behind the
    movie. Now it only skips the movie. While a movie or the startup
    splash plays, Back is removed for every screen, not only for play, so
    a screen that is open at that moment does not get Back either.
  - The probes are `kjk sim probes`, group "in-game screens".
- Breaks and ready checks (`game::party_calls`, `PARTY.md`): Z calls
  or ends a break (during another's, it asks and is told it is not its
  own), Y is ready (the host's after 5 s: go now), the in-game
  menu's autopause button is Pause/Resume (in combat too), the banner (KOTOR's combat
  message) over everything; console `ui break|resume|ready|force`.
- The party's leader (`game::leader_view`, `WORLD-STATE.md`, "The
  leader"): Tab (KOTOR's `ChangeChar`; key mapping "Switch party leader")
  makes the next party member lead, and a click on a companion's portrait
  beside the HUD's own (while the pointer is free: in play the mouse looks)
  makes that one lead (`Action::Lead`, the host's only). The HUD, the bar
  and the pages list the party from the one leading (`cast::party_of`,
  turned as Tab turns it): its portrait in the HUD's big slot, the others
  beside it; the camera, the keys and the use key move it. Levels stay the
  player's own character's. Console `ui portrait 2|3` (a click on the
  second or third portrait); the dump's `lead`.
- The party's bases are K1's Ebon Hawk (`ebo_m12aa`, and `ebo_m40ad` on
  the Leviathan), K1's Taris apartment (`tar_m02af`) and TSL's Ebon Hawk
  (`003ebo`). Their scripts take every companion out of the party and
  stand them around the area. In a base the host's pages also list those
  companions after the party (`cast::pages_of`, the snapshot's
  `waiting`), so the player can change their equipment there, as in the
  original games. The bar's two small portraits then show the character
  before the one shown and the one after it, going round. The HUD still
  shows the party alone.
- Security (`game::lock_view`): U (key mapping "Security") tries the
  nearest locked door or placeable in reach in front of the player
  (`Action::Unlock`); the console's `ui security [spike]` does the same
  with a spike of that template the party carries. The target block
  offers Security too (below). The host's answer is the feedback log's,
  in the game's own lines. `kjk play --skill security=N` gives the
  players N ranks.
  On a pad Security has no chord by default: while the target offers
  Security (its block lists it, `Choice::Unlock`), holding Use's button (X
  by default) for the Hold Time picks the lock, and a tap of it, let go
  sooner, still uses the target, as it is let go (`pad::SECURITY_HOLD`,
  `PadMap::security_hold`). With no Security offered the button has no
  hold and Use acts as it goes down, with no wait. The hold follows Use's
  own (first) button wherever Use is bound, not where another hold is
  bound on that button; Security's own binding, where the player gives
  it one, still works. Whether the target offered Security is kept from
  the button's press to its let-go (`Pressed::locks`). The Layout tab's
  callout on Use's button says "Hold: Security (on a lock)" where nothing
  else holds there (`key_mapping::SECURITY_HOLD_WORDS`), and Security's
  row on the Bindings list says beside its binding "(Hold X on a lock)",
  or "(also hold X on a lock)" where it has a button of its own, shorter
  "(Hold X)" where it does not fit (`key_mapping::security_hold_words`).
  A Security press in play ticks the pad softly as Use's does
  (`pad::USED`, `lock_view::security_tick`), the hold of Use's button and
  Security's own binding alike; only a pad in play with Vibration on
  shakes. These ticks, Use's and the wheel's opening, go to the pad
  whose button went down last (`pad::OwnRumble`, `pad::LastPad`), and to
  every pad only when none is known: a second pad plugged in feels
  nothing. A hit's or a cast's rumble still reaches every pad. The
  menu's save pulse and the hold of Y's rumble and end pulse were each
  their own pad's already. Probes `Security ticks the pad as Use does`,
  `own ticks reach only the pad that pressed`.
  Probe `X held on a lock is Security`.
- Console verbs: `ui open <screen>`, `ui show <layout>`, `ui capture NAME [FOLDER]`
  (the view model of that moment as a capture of play; "Captures of play"
  below), `ui press <TAG>` (`ui press <TAG> 300ms`: that long after the
  command, so a `film` that follows it films the press. With no screen
  open, the press is dropped and the console says so),
  `ui nav up|down|left|right|activate`, `ui type <text>`, `ui back`,
  `ui close`, `ui security [spike]`, `ui use TAG open|close|talk|use` (a
  Use of the nearest object so tagged), `ui wear TEMPLATE` and `ui unwear
  TEMPLATE` (the player's character puts on one of the party's items of
  that template, in the first slot it fits, or takes it off; `ui wear
  TEMPLATE TAG` and `ui unwear TEMPLATE TAG` on the nearest character so
  tagged, a companion; `ui wear TEMPLATE left` into the player's own
  left weapon hand, a second pistol beside the first), `ui target TAG`
  (the target held on the nearest object so tagged or made from that
  template, e.g. `*bag2` for remains, as if the crosshair
  were on it; `ui target` lets it go; a walk there steers headless too), `ui act` (the
  use key on the target; `ui act N`: choice N first, from 0), `ui holster` (the
  holster key), `ui swap` (the weapon swap key), `ui report` (the report key,
  F12: the screenshot, the frames' times and the report box), `ui solo on|off` (solo mode, as
  the solo key turns it), `ui form ROW` (TSL's Form of that `spells.2da` row in use,
  as the next-Form key picks one), `ui portrait 2|3` (a click on the HUD's second
  or third portrait), `ui watch 2|3` (a click on that portrait's pazaak
  icon), `ui set KEY VALUE` (a setting changed as the options screens
  change it: `ui set display.size 800x600`), `ui camera orbit YAW PITCH`
  / `ui camera orbit off` / `ui camera zoom STEPS` (the camera's orbit held
  and turned there, let go, a zoom; `MOVEMENT.md`), `ui photo on` / `ui
  photo on X Y Z PITCH YAW [FOV]` / `ui photo off` (photo mode turned on at
  the shot the player sees or at that place, metres in game space and
  degrees, and turned off), `ui photo speed stopped|tenth|quarter|normal`,
  `ui photo hide` (the player's own character hidden or shown), `ui photo
  step` (one tick of a stopped replay) and `ui photo fly FORWARD RIGHT UP
  [TURN_RIGHT TURN_DOWN]` (the photo camera's move held, each from -1 to 1,
  and its turn in degrees a second; `ui photo fly 0 0 0` lets go;
  `game::photo_mode`), and `ui script upgrade|levelup|party|death|credits|end|box
  <strref>|movie <name>|galaxy <planet> [<available> <selectable>]` (`party` lists no
  companions: `ui open party` in play shows the host's table; rows by commas,
  `ui script galaxy 3 1,3,4,5,6,7,9 3,4,5,6,7`) (a store opens
  with a trade: `kjk play --run k_ptar_larrimsto` on `tar_m02aa`). In a
  conversation: `ui reply N` (the Nth reply offered, 1 to 30, as the
  screen picks it), `ui leave` (Leave; watching a pazaak match, its
  Leave), and on the host's screen `ui
  accept` and `ui end` (the request card's keys; they wait as the keys
  do), for scripted runs and `cargo xtask duo`. `ui reply` also answers in
  a headless run with no keys, such as a save loaded with `--load`.
- `kjk gui probes` runs the checks the approved test `gui_layouts` asserts.
  `kjk gui render k1 <layout>` draws one layout; `kjk gui sweep` paints
  every layout of each install; `kjk gui sheet` makes a contact sheet.
  `kjk gui monkey k1` sends random input to the graphics menu from fixed
  seeds and checks the rules of its flow after every step
  (`--first`, `--seeds`, `--steps`). `--menu controller` and `--menu
  keys` do the same on the controller menu and on Mouse and Keyboard,
  with the real settings code behind the screens and a settings file of
  the run's own (`launcher::gui_pad_monkey`). `KJK_MONKEY_STEPS` replays
  written steps in place of random ones.
- **Control trees** is described in docs/UI-CATALOGUE.md, "Control trees".
- **UI catalogue** is described in docs/UI-CATALOGUE.md.
- **Captures of play** is described in docs/UI-CATALOGUE.md, "Captures of play".
- **The catalogue in the game** is described in docs/UI-CATALOGUE.md, "The catalogue in the game".
- **3D views in the catalogue** is described in docs/UI-CATALOGUE.md, "3D views in the catalogue".
- **Working with the catalogue** is described in docs/UI-LOOP.md.
- **Design tokens** is described in docs/UI-LAYOUTS.md, "Design tokens".
- **Layout files** is described in docs/UI-LAYOUTS.md.
- **Components** is described in docs/UI-COMPONENTS.md.
- Settings live in the user's config folder (`KJK_SETTINGS` overrides it).
- The options (`ui::screens::options`, a table per page): gameplay's
  inverted camera and its Camera page (ours, on TSL's unused second
  reverse box, drawn as the Mouse and Keyboard button is; `optsound`'s layout
  with its sliders hidden and nine copies of its Advanced button in their
  place, `screens::stack_under` and `screens::raise_to`). The nine buttons
  open the Default Camera, Melee Camera and Guns Camera pages and the
  Reticle Settings page (below), set how the camera glides between
  the cameras (On, Steady or Off), how closely the camera follows, whether
  it sways after a turn and the body's fade (`MOVEMENT.md`), and turn the Low Health Vignette on or off
  (`display.low_health_vignette`, on by default). While it is on, no menu,
  conversation or photo mode is open, and the HUD shows the player alive with
  health at a quarter of its most or less, a red vignette comes in from the
  screen's edges over a quarter of a second, starting fast. Once health is
  above a quarter it fades back out over a second and a half, easing in and
  out (`display::low_health`). The composite pass draws it into the world
  under every screen and HUD element (`ui_composite.wgsl`): red at the
  edges, thinning towards the middle, at most 60% opaque, never more than
  a quarter of the way in, with a clear oval middle as wide as the
  screen is, wider on an ultrawide screen. A photo mode shot leaves it
  out. Each of
  the three cameras' pages is the same layout again: distance, height,
  shoulder and field of view on its sliders and the preset on its
  Advanced button, moved into the sliders' box. The default camera's page
  has an "Always Face Forward" button above the sliders (`MOVEMENT.md`).
  The melee and guns' pages have a "Use Default Camera Settings" button above the
  sliders, which grays the sliders and the preset while it is on
  (`Role::Unless`). Mouse and Keyboard (below), the
  four volumes (`SOUND.md`), and the graphics (`game::display`):
  brightness (a gamma over the whole frame in `ui_composite`, a half to
  twice, 1 in the middle), the screen resolution (the graphics menu's
  Window Mode and Resolution rows, `screens::graphics`: windows
  of common sizes that fit the screen, largest first, borderless, and, on
  Linux only, the screen's own fullscreen modes; sizes in the screen's
  pixels; the window's present one chosen). On Windows and macOS the list
  has no fullscreen modes, and a fullscreen display kept in the settings
  opens borderless over the whole screen. On Windows, exclusive fullscreen
  changed the whole desktop's mode and made the game's window topmost. On
  an NVIDIA card with Vulkan the GPU device was lost a second after the
  switch, the game stopped answering, and the player could not get back to
  the desktop without turning the PC off. Borderless changes no mode and
  is not topmost. A change of display is put to the window once, after its
  screen is known. The graphics page also has the anti-aliasing, Lighting
  and v-sync, with Cancel. The anti-aliasing is two rows on the Quality
  tab (`display.msaa`, `game::temporal`, README.md). Anti-Aliasing chooses
  the method. Off, 2x and 4x take that many samples on every camera
  drawing to the window. TAA, FSR, DLAA and DLSS blend frames together.
  FSR is AMD's FSR 3.1 upscaler, offered on every card in a build with
  FSR. DLAA and DLSS are offered where the build has DLSS and the card
  offers it. FSR comes after TAA in the list because both work on every
  card. Upscaling Quality chooses the tier of TAA, FSR or DLSS: Native,
  Quality, Balanced, Performance or Ultra Performance. TAA below Native is
  kjk's own upscaler (`game::upscale`). DLSS has no Native and shows
  Quality in its place. The tier is kept between TAA, FSR and DLSS. A
  Native that TAA or FSR had comes back after a trip through DLSS. When
  FSR fails in a run, the game draws with TAA at the same tier. The
  Anti-Aliasing row then reads "FSR (failed)", and the description of
  both rows says which TAA draws instead (`ViewModel::fsr_failed`). A row of the
  resolution list is chosen by a click, or by Enter or the pad's A. The
  pointer passing over a row does not choose it. This is a deliberate
  difference from KOTOR 2's other lists, where the row under the pointer is
  chosen: the OK button sits under this list, so the pointer crossed the
  rows below the chosen one on its way there, and OK applied the last row
  it crossed. Alt+Enter goes between a window and borderless, and saves
  the choice at once. Applied at once and at the next start.
  The grass check box (`display.grass`, on) hides the area's grass without
  rebuilding it. The Shadows check box steps through Off, Low, High and
  Ultra (`display.shadows`, High). Ultra is offered only on a card that
  traces rays. KOTOR 2's Soft Shadows box is the V-Sync box
  on the advanced page.
  KOTOR 2's Frame Buffer Effects box on the advanced page is Lighting. It
  steps between Classic and Enhanced (`display.lighting`, Classic).
  Classic is the original game's lighting. Enhanced is kjk's own, which
  adds glow to lightsabers, blaster bolts and muzzle flashes
  (`game::rolloff`, LIGHTING-PLAN.md). This is a deliberate change from KOTOR 2's options
  screens.
  The layout's own V-Sync box, the last row of the advanced page, is
  Effects Quality. It steps between Low and High (`display.effects`,
  High). At High, smoke, mist and the other particles of KOTOR's emitters
  are drawn as before. At Low they are drawn at half the frame's width and
  half its height, and then laid over the frame (`game_render::effects_quality`).
  KOTOR 2 has no such option, so this is also a deliberate change.
  KOTOR 2's Anisotropy row on the advanced page, just above Lighting, is
  Ambient Occlusion.
  Its arrows step between Off and On (`display.ambient_occlusion`, Off).
  On darkens the room's light in corners and where characters and objects
  stand close to each other, to walls or to the floor
  (`game::ambient_occlusion`, LIGHTING-PLAN.md). It needs Enhanced lighting,
  and TAA, FSR, DLAA, DLSS or kjk's own upscaler. Under Classic lighting or
  multisampling it has no effect. KOTOR 2 has no such option, so this is
  also a deliberate change.
  During play, the graphics menu is a datapad docked to the window's left
  edge, and the world shows to its right (`game::ui_view::rest_scene`).
  While the machine keeps up, the world beside the datapad is drawn on
  every frame, as in play. In a game played alone, play stands still
  while the datapad is open, as under any menu. The world rests only when
  a frame that draws it takes more than 40 ms. That time is the middle
  time of the last 15 frames that drew the world, or of as many as last
  0.5 seconds. A resting world shows
  its last frame as a still. It is drawn again as rarely as keeps it to
  10% of the time, and no more often than 4 times a second. It goes live
  again once its frames take less than 30 ms. A change can make the frames
  that draw the world at least twice as slow as when the menu opened. The
  game then asks "Keep these settings?" and puts the change back after 15
  seconds without an answer (`game::graphics_guard`).
  Greyed: texture quality,
  the advanced sound page, the feedback list,
  difficulty, auto level-up, autosave and the minigames' axis. `dump`'s
  `display` shows the window. The main page's unused auto-pause button is
  Debug: it starts the combat sandbox alone (`SessionIntent::Sandbox`,
  `COMBAT.md`); only the main menu opens that page.
- Mouse and Keyboard (`options_keymap`, `ui::screens::key_mapping`, the
  layout `kjk:mouse_keyboard` in `data/ui/layouts/mouse_keyboard.toml`) is
  one screen for the mouse's settings and the keyboard's and mouse's
  bindings. The gameplay page's Mouse and Keyboard button opens it (the
  layout's Mouse Settings button; its Key Mapping button is hidden, and
  the Controller button stands in that one's place). It is KOTOR's key
  mapping page with two tabs, Bindings and Settings, as the controller menu
  has them: as far apart as that menu's tabs and centred in the tab row. It
  opens on the tab last open, Bindings the first time (`menu.keys_tab`,
  written when a tab is pressed and read when the screen opens). The bumpers step through them and a click opens one.
  - **Bindings** lists every action with its key or mouse button, in one
    list under section headings: Movement, Combat, Power wheel and action
    bar, Interaction, Party, Camera, Menus, Game and Co-op, and then each
    mod's name over its own bindings. A heading is drawn in the disabled
    colour with a thin rule under it in the colour of the interface's
    lines (`paint::Row::rule`), and the focus passes over it, from the
    keys, the pad and the pointer. One table, `key_mapping::SECTIONS`,
    gives each action its section and its place in it. The controller
    menu's Bindings tab is laid out from the same table, so both lists
    have the same headings in the same order. A section that a device has
    no action of is left out: Chords, which holds the chord modifier, is
    the controller's alone, and so is "Only in the power wheel", after
    Power wheel and action bar (which holds Second set after slot 4: the
    chord that, held, puts A, B, X and Y on slots 5 to 8, LB with RB held
    by default; moved, slots 5 to 8 go with it, and each of them rebinds
    as any action does, its own chord named `SecondSet+South`; an older
    file that binds another action to LB with RB held keeps it, and
    Second set is left unbound, `settings::second_set_kept`), which holds
    Previous power, Next power,
    Previous interaction (wheel), Next interaction (wheel) and Next
    character (wheel) (`key_mapping::WHEEL_ONLY`, `pad::WHEEL_ONLY`). The
    first two step the open power wheel's highlight back and on, the next
    two swap the interaction there, and Next character leads through the
    next party member, and the five act nowhere else, so the keyboard
    binds none of them (the mouse wheel steps the wheel there, and the
    keys' own interaction swaps act with the wheel open). On the
    controller's list the section's five rows are drawn in the
    power wheel's colour (`pad_diagram::WHEEL_COLOUR`, a muted
    lavender), as their callouts and panel rows are on the Layout tab.
    The settings' probe "every binding has a
    section" checks that every action is in exactly one section.
  - **Settings** has the rows of KOTOR's Mouse Settings page, in that page's
    own box with its description box beside it: the Mouse Sensitivity
    slider (`mouse.sensitivity`, shown as the game reads it: a
    hand-edited value that is no number, or NaN, at the default, halfway,
    and the rest kept between its ends) and Invert look (`camera.invert`). The
    description box tells the focused row and takes no focus itself
    (`Screen::takes_focus`). `options_mouse` opens the screen on this tab.
  - Its bottom row is the controller tabs' save flow without presets:
    Back, Save, Default and Discard changes, made and placed by the same
    code as the controller tabs' row (`pad_presets::place_foot`, the
    `FOOT_WIDTHS` switch, Save the main action under `Weighted`) inside
    the list's frame with even margins, the same on both tabs. Edits wait
    for Save: they are in the settings at once, as before, and Save keeps
    them (`key_mapping::KEYS_SAVED`), where Discard changes, or Back's
    question, puts back what the page had when it opened or was last
    saved. Both tabs are one model: Save saves the bindings and the
    mouse's settings, and Discard changes puts both back.
    - Save is greyed, its words still "Save", with no edits. It stays on
      the page and confirms as the controller tabs' Save does: "Saved." at
      the hint bar's left end, the button lit a moment, and a soft pulse
      of the pad whose A pressed it (`ViewModel::pad_saved`,
      `PadSaved::Keys`).
    - Default resets the shown tab alone, as an edit that waits for Save:
      the keyboard's and mouse's bindings on Bindings (`reset` = `keys`),
      the mouse's two settings on Settings (`reset` = `options_mouse`). It
      is greyed where they are the defaults already
      (`ViewModel::key_defaults`, `ViewModel::mouse_defaults`; a mod's
      binding is left out).
    - Discard changes is greyed with no edits. Enter, A or a click on it
      asks "Discard your changes?" first (`pad_presets::Confirm`, No
      focused); so does a two-second hold of the pad's Y, with the ring
      and the rumble of the controller tabs' hold. A tap of Y does
      nothing (it pressed Default).
    - Back (Escape, B, the pad's Menu, the Back button) with edits not
      yet saved asks "You have unsaved changes. Save them?"
      (`keymap_discard`, `pad_unsaved::Ask::keys`) with Save, Discard
      changes and Cancel, the focus on Cancel and no wrapping round: Save
      and Discard changes leave, Cancel stays. With none it leaves. The
      hint bar says Back for Escape and B.
    - A binding changed and not yet saved is drawn in gold on Bindings,
      as the controller's rows are; one saved but not the default's in
      the presets' colour (K1's mint, TSL's sky). The probes
      `kbm_buttons`, `kbm_leave_question`, `kbm_save_discard`,
      `kbm_row_even`, `key_discard` and the settings' "Mouse and
      Keyboard's Save noted and kept" check it.
- The controller menu (`ui::screens::pad_menu`) is kjk's own: three
  screens that share one row of tabs, Layout, Bindings and Settings, where
  the key mapping has its tabs and drawn as those are. The gameplay
  page's Controller button opens it on the tab last open, Layout the
  first time (`menu.controller_tab`). The setting is written when a tab is
  pressed and read when the menu opens, and nothing reads or writes it
  while the game plays. The bumpers step
  through the tabs (`Screen::tabs`) and a click opens one
  (`Intent::Swap`). With the focus on a tab, Left and Right step to the
  tab beside it (`pad_menu::link`). Mouse and Keyboard
  (`options_keymap`, above) has no controller rows.
  An update that moves the controller bindings onto a new layout can
  leave an action without a button: its new default was already another
  action's in the file, so it stays unbound rather than take it
  (`game::settings::place_defaults`). The load notes each such action
  (`note_pad_unbound`: unbound after the steps, not unbound in the file,
  and with a default now; one the player unbound is theirs) in
  `notice.pad_unbound`, and the next time the gameplay page's Controller
  button opens the menu, a message box over it says so once ("After the
  update, Next feat attack has no button. Bind it in the Bindings list.",
  the names as the Bindings list has them, joined "A and B" or "A, B and
  C"; `pad_menu::open_with_notice`). OK, Back or a click closes it, and
  the setting is emptied as it opens, so it never shows again. The
  probes `pad_unbound_notice` and "an update that unbinds a controller
  action says so once" check it.
  As a trial (`pad_menu::SHOW_LINKS`, on), the Layout and Bindings tabs
  link to each other, the same bindings by button and by action. The
  bumper that steps to the other tab carries the cursor's action there
  (`Screen::tab_carry`), and its hint says so where it does. RB on the
  Layout tab's button panel or picker, or on the page with a callout
  focused (its button's first action), hints "Show in Bindings" and
  opens the Bindings tab with its cursor on that action's row
  (`Intent::SwapFor`, the screen opened as `pad_bindings:<action>`); a
  right click on the panel's or picker's row does the same. From under a
  panel the bumpers do nothing else. LB on a bound row of the Bindings
  list hints "Show on Layout" and opens the Layout tab with the focus,
  and so the gold light, on the callout of the action's button: the
  button the cursor is on, the first where it is on "+ Add"
  (`pad_presets:<action>:<button>`); a right click on the row does the
  same. On a row of no binding the bumpers hint Tabs and step the tabs as
  ever. While one bumper carries, the other (which still steps the tabs)
  goes unhinted, as the bar has no room for both at 800x600 in the "With
  guns" view. The "With guns" side is the game's, so it carries across.
  Short of room the hint shortens to "On Layout", then "Layout", never to
  the button alone, which would read as Tabs. The probe `pad_show_links` checks it.
  - **Layout** (`pad_presets`, `ui::screens::pad_presets`, the layout
    `kjk:pad_presets` in `data/ui/layouts/pad_presets.toml`) shows one
    controller preset at a time. Its name stands between two arrows, with
    a line or two under it on what the preset is good for and what it
    gives up. Under those is a drawing of a controller with a callout for
    every button the preset binds (the component `pad_diagram`,
    `UI-COMPONENTS.md`). A callout has a line for what the button does
    clicked and held ("Kick / Hold: Power wheel"), and a line for what
    it does with the chord modifier ("With LB: Low ready or holster", "With LB,
    hold: Free look": a chord's hold names its chord, and only a hold
    of the button alone says "Hold:"), on the chord's second button. The chord modifier's own
    callout says "Chord modifier". The saber throw, kata and ranged feat action on the chord
    modifier with the attack's button is named by what that chord makes
    with a blade, read from the bindings (`pad_presets::under_block`, the
    game's `PadMap::under_block_too` and `kata_too`): "With LB: Perfect
    block" where Block is the modifier alone (Default: the block held and
    the attack), "With LB: Kata" where it is not (LT Block: the alternate
    attack and the attack), each with "With guns, LB: Ranged feat" on a
    line of its own; the controller's Bindings list names the action
    "Perfect block/ranged feat" or "Kata/ranged feat" there
    (`settings::duel_alt_label`), and its "With guns" view "Ranged feat".
    Probe `the chord under the block names what it makes`. RB's callout
    reads "Kick", "Hold: Power wheel", "With LB: Next feat" and "With LB,
    keep held: Action bar 5-8" (Second set, `pad_presets::KEEP_HELD`),
    and each face button's ends "With LB + RB: Action bar slot 5" (A) to 8
    (Y) (`pad_presets::set_lines`), which a drawing short of room says
    "LB+RB: Slot 5" (`pad_diagram::shorthand`); none while Second set is
    unbound. The Layout tab's picker offers Second set, named as in the
    Bindings list, on a slot held with the chord modifier ("With LB,
    hold", `pad_presets::set_slot`), and on no tap, plain hold, tap with
    the modifier or power wheel slot; picking it binds it there by the
    picker's rules (added, the Replace or Swap question, the hold for a
    last button, the cap), and slots 5 to 8, which the Bindings list
    alone binds, follow it with their callouts. Probe
    `pad_picker_second_set`. The Bindings list's entry for Second set
    takes no face button either (its slots', which would read "LB+A+A"):
    A, B, X or Y pressed, alone or with LB, binds nothing, and the entry
    says "Not A, B, X or Y: they use its slots." (probe
    `pad_second_set_no_face`); a file's face chord for it is not read. Wherever Second set is bound, from either
    tab, each button holding it reads "With LB, keep held: Action bar
    5-8", the face buttons' lines name its chord ("With LB + LT: Action
    bar slot 5", each chord where it has two: "With LB + RB or LB + LT"),
    the Default description's last sentence keeps its shipped chord (LB +
    RB), as the rest of the description does, and the Bindings
    list's slots 5 to 8 read "With Second set:" while it is unbound.
    Probe `pad_set_moved_labels`. Probes `pad_set_callouts`, and
    `pad_diagram_plan` for their fit in every box, 800x600 and 1920x1080
    among them. A line after those says what the
    button does while the power wheel is open (the five actions that act
    only there), in the power wheel's colour (`pad_diagram::WHEEL_COLOUR`,
    a muted lavender that is neither game's words nor the accent, and no
    brighter than the lines with the chord modifier): "In power wheel:
    Previous power" on the D-pad's up and on LB by default, "In power
    wheel: Next power" on its down and on LT, "In power wheel: Previous interaction" and "In
    power wheel: Next interaction" on its left and right, "In power
    wheel: Next character" on Y, and "In power wheel, hold:", "In power wheel, with LB:" or "In power wheel, with
    LB, hold:" for a hold or a chord (`pad_diagram::IN_WHEEL`). Where
    those words would make the drawing's words smaller, every such line
    of the drawing says "In wheel" instead (`pad_diagram::IN_WHEEL_SHORT`,
    `pad_diagram::plan`), so the two never stand on one drawing: the
    shorter words show in a small window such as 800x600. The same goes
    for the other shorter words (`pad_diagram::SHORTHANDS`): "Action setup" (and "Bar setup" where even that
    runs into another callout, `pad_diagram::TIGHTEST`),
    "Combat mode", "Save" and "Load" for Quick save and Quick load, and
    the D-pad's buttons by their short names ("LB+Down: Slot 5"; everywhere
    else, in the descriptions, prompts and the panel, a pad names them
    whole: "D-pad down") (a gun's
    lines keep their whole "With guns" prefix). Where a callout's words still
    run into another's, or a leader runs through them (Select's four lines
    at 800x600), the drawing takes smaller words until none does
    (`pad_diagram::CLEAR_SIZES`). A button's
    panel is wider than the layout makes it where its widest row's name
    and action would otherwise run into each other (a small window's
    larger words: "Tap" and "Previous interaction" at 800x600), never
    wider than the drawing. The chord
    modifier is named by its button wherever it is ("With LT:" with the
    modifier moved to LT, "With L1:" on a PlayStation pad). Each click, hold and chord that
    differs from the Default preset is in the presets' colour
    (`pad_diagram::preset_colour`: mint in KOTOR, sky blue in KOTOR 2, one
    line to change each, `K1_PRESET_COLOUR` and `TSL_PRESET`), a saved
    custom preset's as a built-in one's, so the player sees what a preset
    changes. The accent colour (`paint::accent`, KOTOR 2's gold) marks
    only a change the player made and has not saved, over the presets'
    colour. Each row of a callout has its own colour (`pad_diagram::inks`):
    with one row of three changed, that row's words alone are coloured,
    and the callout's leader, its dot and its button on the drawing keep
    their plain colour. Those take the colour only where every row of the
    callout has it (all in the accent; else all coloured, in the presets'
    colour). On the lit callout's band every row is dark, changed or not, with
    no chip of the page's dark fill (probe `pad_row_colours`). The Default's page
    has neither. The arrows (with the mouse) and the triggers step to the next
    preset and round the ends; Left and Right only move the focus, among
    the callouts or along the buttons under the drawing. On a callout they
    move to the nearest callout wholly to that side (a step up or down
    counting three times a step across, `PadPresets::beside_callout`),
    never along its own column, and on the column at that edge they stay.
    Stepping only shows a preset. Apply preset (A or Enter) sets
    the one shown (`pad.preset`), and the page then says In use. The
    page of the preset in use, with no edits, has "Preset active" on its
    Apply button instead, greyed and wider (`PadPresets::active`): the
    focus still rests on it, with its border lit, so that stepping the
    pages from it keeps it there, but A, Enter and a click do nothing on
    it, and the hints name no A for it. Stepping to another page, an
    edit not yet saved (Save, or Save to a custom preset) or bindings
    that stop matching the preset (the modified page) make it a live
    button again. A preset
    holds the game's own actions alone. Applying one leaves every mod's
    controller binding (`modpad.`) as it is, and a saved preset stores
    none. A mod's action bound to a button of the drawing is named on
    that button's callout on every page, with the binding in use. The
    picker asks about a binding a mod's action has and swaps the two,
    as the Bindings list does (`key_mapping::Asking`), and the mod's
    binding changes in use whichever preset is edited. Two
    presets may hold the same bindings, as the Default saved into a slot
    does. Both pages then say In use (`ViewModel::pad_matched`), and the
    edits of either, saved, change the bindings in use. The description is as
    tall as its lines, and the drawing starts under it. Back (B
    or Escape) closes the menu, after the questions below about edits not
    saved or a preset saved and not applied. The tab opens on the preset in use, or on
    the modified page when the bindings match none.
    While the bindings in use match no preset, as after a change on the
    Bindings list, the page of the preset they come from
    (`ViewModel::pad_base`, Default when it is not known) is the modified
    page. It is named "LT Block (modified)" or "Custom #2
    (modified)"
    and says In use. Its description is replaced there, and with edits
    not yet saved: a built-in preset's by "You've changed this preset. Save
    it as a custom preset to keep this layout under its own name."
    (`pad_presets::MODIFIED_DESC`), a saved custom preset's by "You've
    changed this preset. Save over this custom preset or as a new custom
    preset." (`MODIFIED_CUSTOM_DESC`), with no line under it; the preset's own description comes back as soon as the bindings
    match it again or another page shows. A preset's own page describes
    it as it ships (LB, L1, and Second set's shipped chord, LB + RB). The
    description's room is the tallest page's, so the drawing stands at
    one height on every page. Probe `pad_modified_description`. Its drawing shows the bindings in use, with what
    differs from its own preset in the accent colour. It has no Apply.
    Its buttons are Save to a custom preset (A), which opens the save
    box with the slots alone, and Restore LT Block, which
    asks "Restore LT Block? Your current bindings will be
    lost." (its focus on No) and, on Yes, applies the page's own preset.
    Holding the pad's Y for two seconds asks the same (see the hold of Y
    under the edits not yet saved). A saved preset's modified page has
    no Delete. Once the bindings match a preset again, by a save, a
    restore, an Apply or a change back on the list, the page is that
    preset's as before. A built-in preset is never changed.
    Every button has a callout, and one with nothing bound says None,
    faintly. Each callout is a button of the screen's own
    (`BTN_PAD_South`) that the screen puts over the callout's words, so
    the keys, the D-pad, the stick and the pointer move among the
    callouts as among any controls. The callout with the focus is lit:
    its words dark on a band of the accent colour, its leader thicker
    and its button on the drawing filled. A (or Enter, or a click) on a
    callout dims the rest of the drawing and opens a panel in the
    callout's column, under its words or over them, or beside them
    where it fits neither way, with a notch toward them: the button's picture and name, and a row for each way the
    button is pressed with what it does or None: Tap, Hold, With LB and
    With LB, hold. A With LB row with nothing bound shows faintly the
    action that comes through the block there (`pad::THROUGH_BLOCK`: the
    power wheel's hold, Kick's tap, Lock on and Previous or Next
    interaction), also in place of Leave a conversation bound there,
    which acts only for a moment, and its picker says a choice replaces that action while
    blocking, while its cursor is on an action (not on None, which
    replaces nothing) and Block is on the chord modifier alone. The chord modifier's own button has Tap alone, and
    the Menu button has the two rows with the modifier alone. After them
    come the power wheel's rows: In power wheel (the tap while the wheel
    is open) on every button with a Tap row, the chord modifier's too, and
    In power wheel, hold, In power wheel, with LB and In power wheel,
    with LB, hold only where one of the wheel's four actions is bound that
    way, all drawn in the power wheel's colour. The panel names them "In
    wheel" instead where the longer names would not fit their rows beside
    what each does. Under its rows the panel says why the button is coloured, in that
    colour, and only where it is (`pad_presets::panel_note`): "Unsaved
    change to Tap (was: Jump). Save to keep it." in the accent for the
    rows the page's edits change, and "Different from Default: Hold
    (Default: Kick)." in the presets' colour for the rows the preset
    binds otherwise than Default ("Default: nothing" where Default leaves
    it unbound). Each names every one of the button's ways (not the power
    wheel's) that differs, by its row's name ("Unsaved changes to Hold
    (was: nothing) and With LB (was: Slot 1). Save to keep them."), and a
    button with both kinds has both, the change first. A
    plain button's panel says nothing there. The words wrap rather than
    being cut, and the panel is as tall as they make it while it is open. Their picker
    says after what it is for "These only work while the power wheel is
    open." (`pad_presets::WHEEL_HINT`, naming no button, so it holds
    whatever opens the wheel), and has those five alone, under
    "Only in the power wheel", and every other row's picker has every
    action but those five. So an action of each shares the button: Next
    power on the D-pad's up is no clash with Switch weapons, nor the wheel's
    Next interaction on its right with Swap to next interaction, and
    nothing asks twice or swaps them, nor Next character on Y with
    Switch leader. The five clash with each other alone. One of them on LB's In power wheel row (LB alone) makes a press of LB
    in the open wheel step it or swap, and not block. A row
    opens the picker in the same panel: None first, then every action
    under its heading. The headings are the Bindings list's own lines
    (`key_mapping::sectioned`): the sections in the list's order, then
    each mod's name over that mod's actions. A heading with no action to
    pick is left out, and "Other" shows only for an action that no
    section and no mod places. The row's own action is
    marked Current and every other action's buttons at its right. The
    headings are ruled as the Bindings tab's are. It opens beside its
    callout, on the drawing's side (`pad_presets::picker_place`): a
    callout of the left column opens it to its right, toward the
    controller, one of the right column to its left, and one over the
    controller (Inventory, Menu) to the side with more room. It is centred
    on the callout's words across, kept inside the page's box and down to
    the foot of its buttons' row, and as tall as that lets it be, five
    rows at least and fourteen at most (`pad_presets::PICK_ROWS`,
    `PICK_ROWS_MOST`): fourteen by every callout at 800x600 and
    1920x1080, in both games. While it is open the page's preset pager
    (its triggers' pictures and arrows) is hidden, so that only the
    picker's own triggers show; its triggers, arrows and their pictures
    jump its sections alone and never step the preset, nor fall through
    to the page at the first or last section. It may stand over
    the drawing, the page's other callouts, its name and description and
    its buttons' row, drawn over all of them, and over its own leader,
    but never over its own callout's words, nor over the button where
    it can help it: next to the words where the button is clear of the
    box, else past the button, at the widest the picker can be there
    (D-pad down's at 800x600 stands next to its words over the D-pad,
    where nothing clear of it is wide enough). The other side only where
    the drawing's side has no room, and under or over the words, in
    their column, only where neither side has. Where no such place holds
    five rows it stands inside the drawing as the panel does, as tall as
    the room there holds. Its size stays while it is open, and
    it scrolls. An action chosen is
    bound as the Bindings tab binds a button pressed for it
    (`key_mapping::Asking`, one path for both): where the row's own
    actions may not share with it, the picker's words under its list
    name them, and the same action chosen again swaps them. None
    unbinds what the row has. Back closes the picker, then the panel,
    and so does a click outside it. A click on the panel's own heading
    or on the picker's words is inside it. The picker's words are as
    tall as their lines, and the panel with them. Two soft rules divide the
    picker's parts: one under its heading ("A button: Tap"), over its
    section filter, and one between its last row shown and its words
    under them, which moves up with a longer question
    (`pad_presets::pick_rules`). Each is as wide as the rows, short of
    the scroll bar, one pixel thick at 1080 lines, in the colour of the
    interface's lines at 42% opacity, so that neither reads as a
    heading's rule; their few pixels are added to the picker, which
    keeps its rows (fourteen at 800x600 and 1920x1080).
    An edit on the drawing waits for Save: it changes the page's own copy
    (`pad.preset_edit`, `Settings::pad_pending`, `ViewModel::pad_pending`)
    and neither the bindings in use nor the preset, until it is saved.
    The page is then named "Custom #2 (modified)" (or "Default
    (modified)"), its edited buttons are in the accent colour, it has no
    Rename or Delete, and its buttons are Save (on a custom preset; Save
    to a custom preset on a built-in one, which opens the save box with
    the slots alone) and Discard changes, which asks "Discard your
    changes to Custom #2?" (its focus on No) and on Yes drops the edits
    (`pad.preset_pending_discard`). Edits changed back to what the
    preset holds (an action unbound and bound again, or Default's
    bindings set over Default) leave no edits waiting: the page is the
    preset's own again. Holding the pad's Y for two seconds
    asks the same, on this tab and the Bindings tab
    (`pad_menu::Hold`): the hint says "Hold Y: Discard changes" ("Hold Y:
    Restore Default" on the modified page), and a ring fills around Y in
    the hint bar as the hold goes, at the same pace at any frame rate.
    Letting go before two seconds does nothing, and a tap of Y keeps
    what it does (Rename on a saved preset's page, the sections on the
    Bindings tab). With Vibration on, the pad holding Y rumbles while
    the hold goes, from light (strong motor 0.08, weak 0.1) rising
    smoothly to its strongest (0.3, 0.25), then pulses once as the save
    does (0.35, 0.3 for 0.12 s, `pad::HOLD_DONE` is `SAVE_PULSE`) as the
    warning opens, and not while it is open; it stops at
    once when Y is let go, the menu closes, the tab changes, the window
    loses the focus or the pad is unplugged (`pad::hold_rumble_menu`). A box opened over the tab while Y
    is held (a question, the key entry) ends the hold: Y's letting go
    is that box's, so the hold never runs on under it
    (`Screen::covered`). The hint for the hold shows wherever the hold
    does something, beside the tap's hint, and only there: with no
    edits and the bindings matching their preset, there is nothing to
    discard or restore, and no hold is hinted. Save writes the edits into the preset
    (`pad.preset_pending_save`). Where that preset is in use (or the
    built-in one whose edits are saved into a slot was) they are the
    bindings in use at once; else the bindings stay, and the preset is
    one saved but not applied (`ViewModel::pad_unapplied`) until it is
    applied.
    The save buttons (`pad_presets::Saving`, the same on the Layout and
    Bindings tabs): a custom preset's edits have Save, into it, and Save
    as new beside it; a built-in preset's have Save as new alone, as a
    built-in preset is never changed. Its words are "Save as new
    preset" (`pad_presets::SAVE_NEW`), shortened where the row is
    narrow to "Save as new", "Save new" and "As new" in turn, the
    longest that fits; A's hint on it and the unsaved question's answer
    name it whole, the hint shortening only where the bar has no room
    (probe `pad_save_new_words`). Save as new is always the first
    empty slot (a gap before a saved slot first): the edits are saved
    there and it is applied (`pad.preset_pending_save`, `pad.preset`),
    the preset edited keeping its bindings and its name. With every slot
    full it opens the save box, headed "All custom slots are full. Save
    over a preset?" (`pad_unsaved::FULL_TITLE`), its cursor never on the
    preset edited; a slot picked there asks before it is saved over, and
    the edits saved there are applied too. After any save into a slot
    both tabs show that preset: the Layout tab its page, In use and
    Preset active, the Bindings tab "Matches:" its name. Each save leaves
    a note at the hint bar's left end for three seconds, fading at the
    end, until the next key or press (`Screen::hint_note`,
    `pad_presets::SavedNote`): "Saved to Custom #1." (a renamed one by
    its name in quotes), "Saved as Custom #1. Press Y to rename." on the
    Layout tab (Y as the pad in use names it, "Triangle" on a PlayStation
    pad, and F2 while the keys play) and "Saved as Custom #1. Rename it on the Layout tab." on
    the Bindings tab for a built-in preset's edits, "Saved as new:
    Custom #2." and "Saved over Custom #3."; the hints shorten first to
    leave it room. The Save button lights as focused for 0.35 s, as
    Preset active where the save applied the preset, and the pad whose A
    saved pulses once, softly (0.35, 0.3 for 0.12 s), with Vibration on
    (`pad::save_rumble_menu`); a save by the mouse or the keys does not.
    The two tabs are one editor (`key_mapping::browsed`): the edits
    waiting for Save are the same on both, the Bindings list drawing an
    edited row in the accent colour and one that differs from Default in
    the presets' colour, as the drawing does its callouts. The Layout
    tab's page is told to the game (`menu.controller_page`,
    `ViewModel::pad_page`): the Bindings tab shows that preset, its
    "Matches:" line, its bindings and Apply, and the Layout tab opens on
    it again. Both tabs have Back, Save (or Apply, or Preset active), Save
    as new with a custom preset's edits, Default and Discard changes (or
    Restore), and Back asks the same one question on both. Both rows
    come from one model and placement (`pad_presets::Foot`,
    `place_foot`): inside the panel's frame with equal margins and even
    gaps, the same words and short forms on both tabs at every size. How
    wide the buttons are is one switch, `pad_presets::FOOT_WIDTHS`:
    `FootWidths::Weighted` (in use) fills the frame whatever the count of
    buttons, sharing the room by weight, the row's main action (Apply,
    Preset active, Save, or Save as new where it is the one save) one and
    a half times as wide as each other button (`MAIN_WEIGHT`; where Save
    and Save as new both show, both are, as equal choices). Only where
    the window leaves a plain button too narrow for its words, its
    shortest included, do the save buttons give up weight, both alike,
    just enough for those words to fit, never below the others' width
    (`pad_presets::fit_foot`, at the size the row is drawn; probe
    `pad_foot_fits`): at 800x600 the five-button row's saves are about
    1.4 times the others, with "Default" and "Discard" whole, and at
    1024x768 and 1080p every row keeps one and a half. The save beside
    Save reads "Save new" at 800x600, "Save as new" at 1024x768 and
    "Save as new preset" at 1080p; a built-in preset's one save reads
    "Save as new" at 800x600 and "Save as new preset" at 1024x768 and
    1080p. Restore's
    shortest words are "Restore" (after "Restore preset"). Shorter
    words show where the long ones do not fit; `FootWidths::Equal` makes every
    button one width, filling the frame the same way; `FootWidths::Natural` gives each the width its words want
    (Save to a custom preset and Restore wider, an empty slot's Save over
    three places). The probe `pad_foot_both_ways` places the row every
    way, so any of the three can be switched to. The
    tab opens on the page with edits, and the Bindings and Settings tabs
    keep them and ask nothing on a switch. A mod's binding changes in use
    at once, as on the Bindings list. On the modified page of the
    bindings in use (after a change on the Bindings list) an edit changes
    the bindings in use, as the list does. On another page, while the
    bindings are unsaved, a callout opens the save box first. The menu
    opening again drops edits left when it was closed by the game (a
    load, or the player falling).
    With edits not saved, leaving the menu by any way (Back, Menu, the
    Back button, on any tab) or a trigger, arrow or Previous and Next
    stepping to another preset asks "You have unsaved changes to Custom
    #2. Save them?" (`pad_unsaved::PENDING`, `pad_unsaved::Ask`). Its
    answers are Save and apply, Save and Discard changes for a custom
    preset not in use, Save and Discard changes for one in use, and Save
    to a custom preset (the save box) and Discard changes for a built-in
    one, with Cancel, where the focus starts. With Save as new for a
    custom preset (after Save) and in place of Save to a custom preset
    for a built-in one, as the buttons save, at most four answers. Each answer then leaves or
    steps; Cancel stays on the page with the edits. Save and apply saves
    and applies at once, so no second question follows.
    With a custom preset saved and not applied, leaving the menu asks
    "You changed Custom #2 but didn't apply it. Apply it now?"
    (`pad_unsaved::UNAPPLIED`), naming a renamed one as the delete box
    does (`custom preset #1, "Duel"`), with Apply and leave (sets
    `pad.preset` and leaves), Leave without applying, and Cancel, where
    the focus starts, which stays on that preset's page. It is asked of
    the one shown, else of the last saved, and not once it is in use or
    applied, nor on a switch of tabs. The Bindings tab's own box about
    unsaved bindings, when it shows, is the only one asked. The two-choice
    boxes do not wrap round: Down at the last answer stays on Cancel.
    These boxes show their list's scroll bar only while their rows do not
    all fit (`ListView::bar_while_scrolls`); with a few answers they have
    none.
    The built-in presets are two (key layout 20). Default: LB blocks and
    is the chord modifier, LT the alternate attack (Aim with a gun), RT
    attacks (LB+RT the feat or kata), RB tapped kicks and held opens the
    power wheel, the left stick's click is Stealth and the right's
    Lock-On (Saber style, "Pistol grip", with a gun), Select tapped opens
    the equipment and held the map, the D-pad's up tapped switches
    weapons and held holsters, its down tapped changes the saber style
    and held the form, its left and right swap the interaction (Follow
    while spectating); with LB: A, B, X and Y the action bar's slots 1 to
    4, RB tapped the next feat and held Second set (with LB and RB held,
    A, B, X and Y use slots 5 to 8; see the HUD's action bar), the left
    stick Solo, the right stick Lock-On through the
    block (with a gun, Swap shoulder), the D-pad's up tapped the view and
    held Free look, its down tapped Swap shoulder and held Switch combat
    mode, Start tapped Quick save and long held Quick load, Select tapped
    Ready and held Action bar setup. The Inventory has no button.
    LT Block (`lt_block`, named after the pad's left trigger: "L2 Block"
    on a PlayStation pad, `key_mapping::builtin_title`) is Default with LT
    blocking (Aim with a gun) and LB the chord modifier alone: LB+LT is
    the alternate attack, LB+RT the kata (the alternate attack and the
    attack, `PadMap::kata_too`), LT+RT the perfect block. Quick Saber
    Style Swap and its (Alt) were removed: a file whose bindings were one
    of them keeps them, saved in the first empty custom slot as "Quick
    Saber Swap" or "Quick Saber Swap Alt" (a preset's name holds 20
    letters) and in use (`settings::carry_removed`); a file on the old
    Default takes the new one.
    A file of main's layout before this overhaul (layout 15 or older)
    takes Default whatever it held, and keeps the controller bindings it
    had (main's defaults, or the player's own) as a saved preset named
    "Old Controls" (`pad_menu::ORIGINAL_NAME`) in the first empty slot
    (`settings::save_original`). Controller settings that are no binding
    (dead zone, look speed) stay. The slot is marked
    (`padpreset.<n>.old`, `pad_menu::ORIGINAL_MARK`), and its page says
    "Your controller controls from before the update to the new default
    layout, saved for you then. Apply this preset to go back to them.
    Delete or save over this as desired." Saving over it or deleting it
    drops the mark, and the page says what any saved preset says; a
    rename keeps it. Once, over the main menu, a box says so
    (`pad_menu::ORIGINAL_NOTICE`, `ORIGINAL_BOX`): "Your controller
    controls have a new default layout, and it is now in use. Your
    previous controller controls are saved as the custom preset "Old
    Controls". To go back to them, apply that preset on the Layout tab
    of the Controller menu. Mouse and keyboard players can ignore
    this." The probe "an update keeps the old controls" checks it.
    After the two built-in presets come the four custom presets' slots,
    `Custom #1` to `Custom #4` (`key_mapping::PAD_CUSTOM_MAX`). They are
    always there, six pages in all, and each slot keeps its number
    whether it holds a saved preset or is empty. An empty slot's page is
    named "Custom #3 (empty)", says "An empty slot. Save your current
    controller bindings here.", and draws the controller faintly with no
    callouts, so nothing is edited there. Its button says Save current
    bindings here: it asks "Save as a new preset?" and, on Yes, saves
    every binding of the game's own actions as that slot's preset (`pad.preset_save`):
    clicks, holds, chords, the chord modifier and what is unbound. The
    page then shows the saved preset. A saved preset is applied as a
    built-in one is. Its page has a Delete preset button, which X on the
    pad and the Delete key press too. Delete asks "Are you sure you want
    to delete custom preset #N?" (with the name the player gave it after
    the number: `... custom preset #1, "Duel"?`), with No focused, and on Yes the preset is deleted
    (`pad.preset_delete`): its slot is empty again and the page stays on
    it, and the other slots are as they were. The built-in presets'
    pages and the empty slots' have no Delete. A saved preset's page also has
    Rename, which Y on the pad and F2 press too. It opens KOTOR's box for
    a save's name, "Rename preset", holding the preset's name: what is typed
    goes after it, on the keyboard as on the pad (Steam's keyboard shows for a
    pad's player, as for a save's name). While a pad plays, the pad's
    keyboard stands under the box, as under the save rename box: the
    focus starts on its first letter key, and its keys, X (a letter taken
    away) and Y (a space) go after the name; Done does what OK does. OK keeps the name (`pad.preset_rename`, kept as
    `padpreset.N.name`), cut to 20 letters with the spaces at its ends
    dropped. An empty name, or the slot's own, gives back "Custom #N".
    Cancel and Back change nothing, and X and Y reach nothing under the
    box (without a pad they do nothing). The name shows wherever the
    preset's does: the page, "<name> (modified)" and "Restore <name>",
    the line over the Bindings list, the save box's rows and its questions,
    and the delete question. Saving over the preset or editing it keeps
    its name. Deleting it drops the name. A name never names the preset
    in the settings, which go by the slot's number, so two presets may
    share a name, or have a built-in one's. Built-in presets, empty slots
    and the modified page have no Rename. The buttons at the foot
    of the page say what the page offers and are clicked with the mouse:
    Back, Apply (Save current bindings here on an empty slot)
    and, on a saved preset's page alone, Delete preset and Rename. The button says
    Apply alone, because Apply preset does not fit it on one line in a
    4:3 window. While a pad
    plays, the hint bar names the same on the pad's buttons: A for Apply
    preset or Save current bindings here (`Screen::select_hint`), X for
    Delete preset and Y for Rename where there are, and B for Back. The
    hint bar also names the pad's Select (View, Create, Share or minus)
    with the controller type: "Controller type: Xbox (automatic)" while
    the setting is Automatic, naming the pad in use, else the type chosen
    ("Controller type: PlayStation 5"). Where the hints do not fit the
    window's width (800x600, 1024x768), every hint with shorter words takes
    them at once, a step at a time (`paint::Hint::shorter`): "(auto)" for
    "(automatic)", then "PS5", "PS4" and "Nintendo Pro" for the longer
    names, then "Type:" for "Controller type:", then the type alone;
    "Save as preset" and "Hold: Restore", as their buttons say where they
    are too narrow. Select steps the setting to the
    type after the one drawn (Xbox, PlayStation 5, PlayStation 4, Steam
    Deck, Steam Controller, Nintendo Pro Controller, then Xbox again),
    never to Automatic, so a press always changes the drawing; only the
    Settings tab goes back to Automatic. Select does this while no panel
    is open; under a panel, in the boxes the page opens and while the
    Bindings tab waits for a button to bind, it does what it did before.
    While the keys play the same words stand at the page's foot, on the
    hint bar's dark band where the hints would be (`Screen::key_hints`),
    so they read over the frame's art, and a click steps them (`BTN_PADTYPE`, which
    never takes the focus; no key steps them). The description has the
    room of the longest any page has, so the drawing stands at one
    height on every page. The settings keep
    a saved preset as `padpreset.N.` and each binding's own setting
    (`padpreset.1.pad.jump`), N from 1 to 4, so it lasts between runs. A
    settings file with presets numbered past the fourth, which earlier
    builds wrote, has them dropped when it is read.
  - **Bindings** (`pad_bindings`) is the key mapping's screen
    (`ui::screens::key_mapping`) on the controller's bindings alone: the
    list of actions with each one's buttons, worded as the Layout tab's
    callouts are ("Hold:" before a held one, "With LB:" and "With LB,
    hold:" before a chord's, with the button's picture after the words),
    the entry that asks for a button, the question (Swap or Replace,
    `bind_more::Ask`) before it takes another action's, and the question before unsaved changes are left.
    A line over the list, which stays as the list scrolls, names the
    preset the bindings match: "Matches: LT Block" or
    "Matches: Custom #2". When they match none it names the preset they
    come from, as the Layout tab's modified page does: "Matches: LT
    Block (modified)", and the same where a preset has edits
    not yet saved. The bindings follow under their sections' headings,
    Chords first. Previous power, Next
    power, the wheel's Previous and Next interaction and Next character
    are under "Only
    in the power wheel", drawn in the power wheel's colour, and may be
    bound to any button, click, hold or chord, LB alone too, beside any
    other action with no question asked (`key_mapping::Asking::others`),
    but no two of the five to one.
    An edit in this list is an edit not yet saved of the preset in use
    (or of the preset that has edits already), as an edit on the Layout
    tab is (`pad.preset_edit`): the bindings in use change only once it
    is saved. Where the bindings match no preset (the modified page) an
    edit changes the bindings in use, as before. The buttons are the
    Layout tab's: Back; Save (a custom preset's edits, into it), Save to
    a custom preset (a built-in one's, or bindings that match none: the
    save box with the slots alone), or "Preset active", greyed, with
    nothing to save; Default; and Discard changes (or Restore
    <preset> on the modified page), as on the Layout tab, with the hold
    of Y. Default asks first ("Set the bindings of Custom #2 back to
    Default's? Nothing is saved until you save it.") and on Yes makes
    Default's bindings the preset's edits not yet saved; on the
    modified page it asks "Set your bindings back to Default's?" and puts
    the bindings in use back to Default's and every mod's controller
    binding to its own default (`reset` = `pad`). No Default changes a
    saved preset, nor Mouse and Keyboard's. Back, and the pad's Menu,
    leave as Back does on the other tabs: with edits not yet saved or
    unsaved bindings they ask first. With a binding changed live on the
    modified page, Back asks about the unsaved bindings as the menu's box
    does (`pad_unsaved::SaveAs`).
    The section filter (`screens::section_filter`) stands at the right
    of the line over the list, its right edge on the list's frame, and
    in the Layout tab's picker in a box of its own under its heading. It
    reads "LT ◄ Combat ▼ Y ► RT": the selected row's section (on a
    heading, its own; on the picker's None, the first), cut to fit
    ("Power wheel and act.") where the window is small, and the box as
    wide as its longest name needs. A tap of Y or a click opens its
    dropdown, a row a section, which opens on the selected row's
    section, lit, and is as tall as all the sections need, with no
    scroll bar (`section_filter::fit_drop`; a bar only if the list
    below is too short for them all, which it is not at 800x600); A or a click jumps the list there, and B or Y closes it
    without a jump. LT and RT, or a click on the arrows, jump to the
    section before or after the selected row's, stopping at the ends,
    where LT's or RT's picture is dimmed and its arrow faded. A jump
    lights the heading it lands on in the list's highlight colour,
    faintly, fading out over 0.6 s. A step that moves also lights
    its side for 0.18 s: the arrow and the trigger's picture in the
    highlight colour and 10% larger, easing back
    (`section_filter::Pressed`, `paint::PRESSED`); a press again starts
    it over, and a press at an end, which moves nothing, lights nothing.
    The Layout tab's preset pager (LT ◄ name ► RT) lights so too, as a
    step lands: a step the unsaved question stops lights nothing, and
    one taken once the question is answered lights then. On Mouse and
    Keyboard the pictures are hidden and the arrows alone light. Scrolling with the wheel alone
    keeps the section named. The Y, LT and RT pictures show for the pad
    played and hide while the keys play; the arrows and ▼ stay. While a
    binding waits for its button, Y and the triggers bind and reach no
    filter. The hints say "Y: Sections" and "LT/RT: Section"; while the
    dropdown is open, "Y: Sections" alone, as the triggers and the hold
    of Y wait for it to close. A click outside the open dropdown, or on
    its box, closes it without a jump, on the Bindings tab as in the
    picker.
    The entry that asks for
    a button is as wide as its longest line and as tall as its lines,
    so it never scrolls, and the hint bar names no
    button while it is open, because every button is the entry's.
  - **With guns** (`key_mapping::WITH_GUNS`, one constant for the words
    everywhere). Every controller binding is its binding with any weapon
    and may have one apart for when the character has a gun: a ranged
    weapon in the right hand, drawn or holstered (`pad::GunMode`, read
    from the equipped weapon slot alone, so a medpac, a stim, a shield
    or a Force power never changes it; a lightsaber with a blaster in
    the left hand is no gun, and nothing equipped, a melee weapon or a
    weapon not known is none either). A "With guns" binding is a
    button's: it says what that button does with a gun, and adds the
    button to the action's, which keeps its own binding too unless
    another's "With guns" binding is on that. So with RS clicked as
    Saber style with a gun, the D-pad's down is Saber style still.
    Without a gun, and on a button with none, the binding with any
    weapon stands. A button held through a change keeps the bindings it
    was pressed with until it is let go. The settings keep them as
    `pad_gun.<action>` beside `pad.<action>`: the buttons the action has
    besides its own with a gun, joined with commas
    (`key_mapping::GUN_SEPARATOR`, `pad_gun.saber_style =
    RightThumb,West`; an older file's single one loads as it was), or
    `same` where the defaults give the action one apart and the player
    cleared it ("Same as all weapons" on LT keeps LT the alternate
    attack with a gun: `pad_gun.aim = same`). A "With guns" binding is
    never none: unbinding one clears it, so the action is as with any
    weapon, and a file's `none` (older, or made by hand) reads as no
    override. An old settings file without them loads as before.
    Presets carry them: in each built-in preset LT is the alternate
    attack alone with all weapons and Aim with a gun (Aim has no button
    with all weapons, so its row there reads "Unbound (With guns: LT)",
    and LT's callout "Alt attack" with the line "With guns: Aim"),
    and both, whose RS click is Lock-On, bind it to Saber style with a
    gun (`pad::GUN`), which with a pistol switches its grip
    (`grip_view`), and LB+RS to Swap shoulder with a gun (with all
    weapons LB+RS is nothing, so Lock-On comes through the block). With a gun Saber style is called
    "Pistol grip" (`key_mapping::GUN_NAMES`): on the "With guns"
    callout lines, in the "With guns" view of the Bindings list and in
    the picker there.
    With a gun, Aim also presses the alternate attack (`pad::AIM_ALSO`),
    from any binding, "With guns" or not, and a button that went down
    with a gun keeps doing so while held: the alternate attack draws a
    gun put away (an attack raises it) and Aim raises it to the sights,
    so LT with a gun sends the sim just what it sent before there was a
    "With guns" layer, when LT was the alternate attack and Aim both.
    Without a gun Aim adds nothing, and LT sends the alternate attack
    alone: Aim's hold did nothing there (the sim raises a blaster alone,
    `sim::world::firing`), and a probe sees the same snapshots with it
    and without it for a lightsaber, a melee weapon, bare hands and
    nothing (`pad::probes::aim_inert`). An LT press that starts without a
    gun keeps its layer while held, so a weapon switch to a blaster in
    the middle of one aims only from the next press. A saved custom
    preset, or bindings, with Aim on LT keep it. Mouse and
    Keyboard keeps one set of bindings: the settings read
    `key_gun.<action>` too, so a keyboard layer later needs no new
    format, but nothing shows or sets it.
    A "With guns" binding takes its button from what the other actions
    have on it with any weapon (`pad::gun_displaces`), except an action
    of the power wheel or one only for a moment (Leave), which keep
    theirs. A switch, `[ All weapons | With guns ] X`, chooses which
    bindings a list shows and edits: on the Layout tab's picker at the
    right of its heading, and on the Bindings tab's line over its list
    just left of the section filter. X switches it (Square on a PlayStation pad; the picture follows
    the controller type, as the filter's Y does), Tab on the keyboard,
    and a click on it. The side chosen is bright, "With guns" in the
    guns' colour, and lights for a moment as it switches; the list keeps
    its place. The game keeps the side while the controller menu is open
    (`key_mapping::GUN_VIEW`), not in the settings; the menu opens on
    All weapons. On the Layout tab's
    page X stays Delete; only the picker has the switch. While a binding
    waits for its button, X binds. Binding an action with guns, in the
    picker or the Bindings list, adds that button to its "With guns"
    ones (its own binding stays), asking Swap or Replace where another
    action is on that button with a gun (below); unbinding clears the ones it has
    with guns. In the "With guns" view the picker's
    first row is "Same as all weapons" in place of "None", which
    clears what the slot has apart with a gun, and its words start with what the slot does with
    a gun now and in Default ("With guns: Aim. Default: same as all
    weapons."). The Bindings list in that view shows each action's
    binding with a gun: a row the same as with any weapon dim, saying
    "(same as all weapons)", and a row with a "With guns" binding of its
    own bright in the guns' colour, gold while not yet saved and in the
    presets' colour where it differs from Default's, as the other rows,
    with the buttons it has besides with a gun in the guns' colour: each
    named after the faded ones it has from All weapons.
    Unbinding a row there clears its "With guns" binding. The
    alternate attack, whose LT Aim takes with a gun, is pressed by Aim
    there (below): that view shows it dim on Aim's binding, "(with
    Aim)", and the All weapons view says nothing beside it. Another row
    whose button another's "With guns" binding takes says so, by the
    button and the action, in the dim colour (`key_mapping::taken_words`,
    the words one line, `TAKEN_WORDS`): "(With guns: RS is Pistol grip)",
    or "(Guns: RS is Pistol grip)" and then "(Guns: Pistol grip)" where the
    longer does not fit, with all weapons; "(RS is Pistol grip)" in the
    "With guns" view, the button named as the list names buttons. With
    all weapons, a row with more buttons with a gun says so in the guns'
    colour just left of its own binding, "(With guns: also RS)", or
    "(Guns: also RS)" where the longer does not fit ("(With guns: LT)"
    where its own binding is taken), or nothing where neither does: it never
    cuts or moves the binding (`paint::Row::aside`). While it is not
    yet saved it is gold, its button pictures tinted gold too, and never
    underlined: in the controller's Bindings list an underline marks the
    focused button or "+ Add" alone (probe `pad_underline_focus_only`). A
    click on the note switches to the "With guns" view, as X does, the row
    selected and the list where it was; the controller never focuses it,
    and Mouse and Keyboard's list takes no such click
    (`paint::on_aside`, `Screen::aside`). The button the highlight is on
    in a row stays across a switch of views, or the row's last where it has
    fewer (probe `pad_gun_note_click`). The
    drawing adds a line to the callout of a button that does another
    action with a gun (never "None": a way of pressing left with nothing
    with a gun has no line): "With guns: Aim", "With guns, hold: Reload", "With
    guns, LB: ..." and "With guns, LB hold: ...", each way of pressing on a
    line of its own and never shortened, a small window taking smaller
    words instead (`Callout::gun`, `pad_presets::gun_lines`,
    `pad_diagram::GUN_PREFIX`; probe `pad_gun_callout_prefixes`). The chord
    named Perfect block or Kata has its gun's line too, "With guns, LB:
    Ranged feat", though its action is the same with a gun. In
    the guns' colour (`pad_diagram::gun_colour`: KOTOR's coral,
    `K1_GUN`, KOTOR 2's rose, `TSL_GUN`, each one line to switch among
    its candidates; neither gold, the wheel's lavender, the presets'
    mint or sky, the leaders' white nor a warning's red). In the
    "With guns" view the Bindings list's frame and the picker's panel
    are washed with the guns' colour, 12% over their own fill and under
    their words (`key_mapping::GUN_WASH`, one line to tune), with no
    border of its own: the guns' words, the faded rows, the gold of an
    edit and the presets' colour read on it as on the plain fill. It
    comes and goes at once with the switch; the All weapons view and the
    rest of the screen are as they were. The two tabs
    edit one copy: Save, Save as new preset, Discard changes, Default,
    the unsaved question and "Preset active" count the "With guns"
    bindings with the rest.
  - **Older and hand-edited settings files.** A file of an older key
    layout keeps its bindings, and where a controller default moved since,
    the old default is written out so the action acts as it did
    (`settings::new_defaults`, `new_defaults_20`). Where that old default
    is a chord the player set for another action that may not share it
    (`settings::player_holds`; a layout 16 file with Jump set on the
    D-pad's up, where Next feat's old default was), the action the player
    did not set takes its new default instead (Next feat: LB with RB), or
    goes unbound where that is another action's already (Kick kept on LB
    with RB from before layout 19, as in most such files: `default_taken`);
    one the player set keeps it.
    Probe `layout 16 moves the default off a chord the player set`. A
    `pad.modifier` edited by hand, so that chords name the left bumper as
    their modifier and none names the new button (the menu's own move
    trades the two buttons' bindings, so a file it wrote never has that) goes back to the left
    bumper as the file is read, with a warning in the log
    (`Settings::stray_modifier`); before, the "LB+..." chords stayed on
    the left bumper in play while the menus and the HUD named them on the
    new button. Probe `a hand-edited chord modifier goes back to LB`.
  - **Several buttons** (`key_mapping::MAX_BUTTONS`, `bind_more`). A
    controller action may be on up to three buttons with all weapons
    (one constant). It is held while any of them is (`pad::PadMap::more`,
    the same `extra` chords the "With guns" layer uses), and the HUD's
    prompts name the first. The settings keep them in the one value,
    joined with commas (`pad.saber_style = DPadDown,RightThumb`); an
    older file's single chord loads and is written as it was, the same
    button named twice is kept once, and past three the rest are dropped
    (`settings::pad_chords_named`). The built-in presets give each action
    one. The chord modifier has one button always; moving it moves every
    button of every action through it, Block's others staying where they
    are. Mouse and Keyboard keeps one key an action.
    The Bindings list's row shows its buttons as their pictures, in the
    glyphs of the pad played with last, joined with commas at its right
    end, unboxed (`paint::Row::commas`, `key_mapping::comma_shown`): a
    chord as one picture (LB, a plus and A), a hold's with "(hold)"
    after it and a long hold's with "(long hold)"
    (`key_mapping::LONG_HELD_WORD`). On the row the cursor is on a
    highlight (the list's highlight colour, a thick underline in the
    accent colour, or in the guns' colour on a gun button) sits on one
    button; in the "With guns" view a gun button's picture is tinted in
    the guns' colour (gold while not yet saved), with no underline but
    the focus's, and "+ Add"
    (`key_mapping::ADD_WORDS`) follows them while the action may have
    more (none at all at the cap, `MAX_BUTTONS`): with no comma, further
    off than a comma (`paint::ADD_APART`, 1.75 comma gaps), in the dim
    colour while the highlight is elsewhere and in the focus colour,
    underlined, while it is on "+ Add" (`paint::comma_tint`, probe
    `pad_comma_add`). Up and Down step the rows, Left and Right move the
    highlight along a row's buttons (stopping at the ends), A rebinds the
    button highlighted or on "+ Add" adds one, and a click on a button's
    name or "+ Add" picks it too. A row too wide for its words (an
    800x600 window) shows its first button and "+2" until the cursor
    comes to it. In the "With guns" view the buttons a row has from All
    weapons are faded, and A there does nothing: the hint says "Set
    under All weapons. X switches to it."; the buttons its "With guns"
    binding adds are in the guns' colour, and "+ Add" there adds a gun
    button. The parentheticals such as "(With guns: also Y (hold))" show
    their buttons as pictures too and their actions as words
    (`Row::aside_buttons`).
    The key entry for one more button (from "+ Add") is headed "Jump:
    Add a button" ("Add a gun button" in the "With guns" view), with no
    "Now:" line (`KeyEntry::add_heading`).
    A button pressed for an action that another action is on asks, in
    the questions' box (`bind_more::Ask`): "Kick is already on RB."
    [ Swap ] [ Replace ], and one line under the answers that says what
    the focused one does (or the one the mouse moved onto last, the
    greyed one too), made from the settings it makes (probe `pad_ask_result_lines`). The question names
    only the actions an answer changes. Swap has the focus, so A, A swaps
    as before: the other action takes the old button of the button bound
    (only that one: its other buttons stay), or, from "+ Add", loses the
    button ("Jump moves to B. Crouch moves to A."; "Crouch's B becomes
    A." where Crouch has more buttons). Replace (the same word as the
    Layout tab's picker; "Add here too" before) moves the button and the
    other has it no more: on a box chosen it takes that box's place
    ("Jump's A becomes B. Crouch loses B."), and from "+ Add" the action has
    it beside its others ("Jump is added to B. Crouch loses B."). The
    line wraps to two lines at most, the box widening first and then its
    words a little smaller. A box's Replace never meets the cap (it adds
    no button). Where one more from "+ Add" would pass three buttons Replace
    is greyed (also where the button is the other's last: at the cap it
    would only take the button away), the focus never lands on it, and
    its line
    says so ("Jump already has 3 buttons."). Where the button is the
    other's only one it is dimmed but may be focused, its line "Crouch
    will have no button. Hold A to replace anyway." (A as the controller
    type draws it; "Hold Enter" on the keyboard): a tap does nothing but
    flash that line, and A (Enter, or the mouse's button on it) held for
    `bind_more::CONFIRM_HOLD_SECONDS` (1 s, half the menu's hold of Y,
    `pad_menu::HOLD_SECONDS`) fills the ring on A's hint as the menu's
    holds do, with their rumble rising (`Screen::held_button`), then
    replaces with the save's pulse (`HOLD_DONE`), leaving the other
    action unbound; let go sooner, nothing changes (probe
    `pad_ask_hold`). With both, the first. B cancels. The two answers
    stop at their ends. The Layout tab's picker adds: an action picked
    for a button takes it beside its others (nothing where it has it
    already), with no question where it is free or shared. Where another
    action is on it the question is [ Swap ] [ Replace ]
    (`bind_more::pick_word`): Replace gives the action the button and
    takes it from the other, which keeps its others (dimmed for the same
    hold where it is the other's last); Swap, offered only where the
    action is on one button (and focused first then, else Replace),
    gives the other that button. An action on three buttons first asks
    which of them the button replaces, its buttons as pictures, and
    Cancel ("Jump is on 3 buttons. Which one does RB replace?",
    `bind_more::replacing_word`); the button then takes that one's place,
    by the same question where it is taken (probe `pad_picker_adds`).
    None takes the actions off the button alone, as before. Two
    actions that share (`KeyRow::shares`) are never asked about, nor are
    Block and the chord modifier, either way. Unbinding (hold LS + RS)
    clears the button chosen alone; the last leaves "Unbound", with "+ Add"
    still there. The "With guns" view (the Bindings list's and the
    picker's) asks the same question about the actions on the button
    with a gun (`gun_rows`), ending "with guns" ("Pistol grip is
    already on RS with guns."): Replace gives the action the button
    with a gun and takes it from the others there alone, Swap gives
    them its old one with a gun, and the result line names the action
    by its row ("Crouch is added to RS. Pistol grip loses RS."; probe
    `pad_gun_view_asks`). Leave a conversation, which a gun's binding
    never takes (`pad::gun_displaces`), is never asked about there.
    On a controller Leave a conversation shares a button with any play
    action (`settings::pad_shares`; the other moments, a join request's
    Accept and End, keep their own pairs): it acts only in a
    conversation, where no play action does, so binding an action onto
    its button asks nothing about it and never moves it (Jump onto B
    asks about Crouch alone, and Leave stays on B), and Leave bound onto
    a play action's button asks nothing either. Mouse and Keyboard is as
    on main. Probe `leave a conversation shares any play action`. The Layout tab's drawing and picker read each button
    (`key_mapping::spread`), so a callout names the action on each of
    its buttons. Save, Save as new preset, Discard changes, Default, the
    unsaved question, "Preset active" and the colours of an edit and of
    a preset count every button.
  - **Unsaved bindings** (`ui::screens::pad_unsaved`). The bindings are
    unsaved (`ViewModel::pad_unsaved`) while they match no preset and
    differ from what they were when the controller menu opened, or when
    a preset was last saved or applied (the game notes those:
    `pad.preset_snapshot`). One box asks about them everywhere, the
    save box (`pad_save_as`), titled "Save your changes?". It lists the
    four slots in order, an empty one as "Custom #3 (empty)", then one
    row that saves nothing, and Cancel under the list. An empty slot
    takes the bindings at once (`pad.preset_save`). A saved preset asks
    "Overwrite Custom #2?" first and, on Yes, replaces that preset
    alone. Cancel stays where the box was opened. The cursor starts on
    the first empty slot. With no slot empty it starts on the row that
    saves nothing, so a quick press never replaces a preset. The box
    opens when the menu is left with unsaved bindings: by Back (or the
    pad's Menu) on any tab (on the Bindings tab once nothing changed
    live on its list). Its next row is then
    "Use without saving as preset", which closes the menu with the
    bindings as they are, and the Layout tab shows them as its modified
    page. Opened by Back it has one more row, "Discard changes", which
    puts back the bindings the menu opened with, or last saved or
    applied (`pad.preset_restore`), and closes the menu. The pad and the
    arrow keys go round the box: Down on Cancel goes to the first slot
    and Up on the first slot to Cancel. A question with two answers
    (Yes and No: Overwrite, Discard, Restore, Default, Quit) stops at its ends instead, so
    the lit answer is never in doubt. The pad's X does nothing on the box and
    on its questions, whose hint bar names A alone. The preset the bindings come from
    is kept in the settings (`pad_base`, written only when it changes),
    so bindings changed from LT Block are still "LT
    Block (modified)" after a restart. A file from before it was kept shows
    them as "Default (modified)". It opens when a preset is
    applied over bindings that match none, with "Discard and apply" as
    its last row, and a save there is followed by the apply. It opens
    with the slots alone from the modified page's Save button and
    before an edit on another page's drawing. Switching tabs and
    stepping between the Layout tab's pages ask nothing.
  - **Settings** (`options_controller`) is the controller's options page
    as it was (`ui::screens::options`): look speed, hold time, dead zone,
    vibration and the rest, with the tabs added over them. Its box holds,
    from the top: Look Speed, ADS Look Speed, Look Curve, Stick Dead Zone,
    the four check boxes two to a row (Toggle crouch and Invert look, then
    Vibration and Aim assist), Hold Time, the "Controller type" row, and
    last Input Device (`input.devices`: Automatic, Controller Only, or
    Keyboard and Mouse Only, `game::input_devices`). The box reaches down
    to Aim Assist Tuning, which alone stands under it. Hold Time, the
    controller type and Input Device stand at the box's foot,
    and the two check-box rows are spread over the room between Stick Dead
    Zone and Hold Time. A check box's words stand right of its mark. The
    two columns are halves where every check box's words fit in their
    half. Where they do not (at 800x600, "Toggle crouch"), the left column
    is just as wide as its words need, measured in the font as drawn, and
    the right column takes the rest; both rows split alike, so the marks
    line up (`options::split_pairs`, again at every new window size). The
    help's box runs down beside the box, as low as Aim Assist Tuning. Its
    last line, faded as secondary words are, always reads "Changes take
    effect immediately." (on two lines where the box is narrow, as at
    800x600); the help's words end above it and scroll where they are
    longer. Left and Right move between the two check boxes of a row, and
    Up and Down from row to row (the focus goes to the nearest control that
    way, but Down from Stick Dead Zone and Up from Hold Time go to the left
    check box of the nearest row). The focus starts on Look Speed. The
    "Controller type" row (`pad.kind`) is a stepped button
    with minus and plus arrows, as ADS Look Speed and Hold Time are: Left
    and Right (or a click on an arrow) step it back and on, stopping at the
    ends, and a press steps it on and wraps. It steps
    through Automatic (the default, and a file without the setting), Xbox,
    PlayStation 5, PlayStation 4, Steam Deck, Steam Controller and
    Nintendo Pro Controller. Automatic follows the pad in use, by its
    maker's and model's ids (`game::pad::PadKind::of`), and shows Xbox's
    where it cannot tell. Steam Input's virtual pad (Valve's 0x11ff) is
    first what Steam Input says is behind it, where Steam is running and
    lists one kind of controller (`game::pad::SteamPads`, asked by
    `steam_join`); without Steam it is as before. Its row names the pad it found ("Controller
    type: Automatic (PlayStation 5)" reads "Controller type: PlayStation
    5 (automatic)"), in the same shorter words as the Layout tab's hint
    where the row is too narrow for them (`options::pad_type_shorter`;
    "Steam Controller (auto)" at 800x600). Any other type names every button prompt in the game
    as that pad's and draws its controller on the Layout tab, at once. It
    never changes a binding: the bindings are by a button's place, so the
    bottom face button jumps on every pad, named B on Nintendo's.

    As a trial (`options::DEVICE_ROW_PAIRED`, on), the controller type and
    Input Device share one row at the box's foot, half of it each with the
    check boxes' gap between them, so the check-box rows get the row
    freed (`options::pair_device_row`). There the type has no arrows:
    Left and Right go between the two, Up to Hold Time and Down to Aim
    Assist Tuning, and a press (or a click) steps the type on and wraps.
    Both show their words on one line, the longest that fits
    (`options::pad_type_paired`, `input_paired`): "Controller: Xbox
    (automatic)" and "Input: Automatic" where there is room, "Xbox
    (automatic)" where less, and at 800x600 "Auto: Xbox",
    "PS5", "Deck", "Steam Pad" or "Switch Pro" beside "Input: Auto",
    "Pad only" or "Keys/mouse". The const off puts them back on a row
    each, as above. The help scrolls by whole lines, so no line is cut
    through over "Changes take effect immediately." at any size.

  The probes `pad_menu`, `pad_presets_screen`, `pad_presets_callouts`,
  `pad_presets_custom`, `pad_presets_edit`, `pad_unsaved`, `pad_save_box`,
  `pad_modified_page`, `pad_modified_save`, `pad_modified_revert`,
  `pad_modified_apply`, `pad_layout_shows_list`, `pad_picker_headings`,
  `pad_diagram_plan`, `pad_discard_changes`, `pad_save_box_round`,
  `pad_pending_edits`, `pad_pending_asks`, `pad_unapplied`,
  `pad_preset_colours`, `pad_picker_rows`, `question_box_bar`,
  `pad_settings_fit`, `pad_settings_moves`, `pad_settings_help_lines`,
  `pad_settings_device_row`, `pad_show_links`, `menu_tabs_remembered`,
  `pad_bindings_save`, `pad_y_hold_layout`, `pad_y_hold_bindings`, the
  `pad_sections_*` probes (the section filter, its pager and its lit
  heading, the dropdown opening lit on its section with no bar, and the
  picker keeping the page's preset), `pad_hold_covered_*`, `keys_mouse_sensitivity_read`, `pad_sections_click_outside`,
  `pad_sections_open_hints`, `pad_sections_y_from_page`, `pad_picker_rule`,
  `pad_hold_hinted`, `pad_hover_hidden`, `pad_hold_end_told_*`,
  `pad_tabs_connected_*`, `pad_save_flow_*`, `pad_save_notes`,
  `pad_alt_preset`, `pad_matches_shorter` and `pad_pager_pressed_*` (`kjk gui probes`), and `rumble menu hold`, `rumble menu hold pulses at its end alone`,
  `rumble menu save pulses the pad that saved`, `controller saves as new, applied and kept`,
  `layout 20 keeps a removed preset as a saved one`, `LT Block blocks, kata and perfect block`, `presets drawn`, `custom controller presets`,
  `controller preset edits`, `controller edits wait for Save`, "the preset the bindings
  come from is kept" and "menu tabs remembered across a reload" (`kjk sim
  probes`)
  check all of this.
- The Interface page (`options_interface`) is kjk's own. KOTOR 2 has no
  such page. The graphics page opens it from the unused force speed box,
  drawn as a button (or added one row below the grass box when a
  pre-Aspyr or modded graphics layout lacks `CB_FORCESPEED`). The page is a list of option rows on the Feedback
  page's layout (`optfeedback`), under the title "Interface", with the
  Feedback page's description box, Default button and Close button. Any
  options page can be built as such a list (`screens::options::Line`). A
  row is a check box, a stepped choice or a button that opens another
  page. A check box row works as the Feedback page's rows do. A stepped
  row shows its name and its value ("Menu width: Up to 16:9") and has no
  check box. A click, Enter, the pad's A or the X key steps it to its next
  value, and the last value wraps to the first. Left and Right on the
  keyboard and the pad step it back and on while it is the list's cursor
  row. The Feedback page itself is KOTOR 2's and is unchanged. The
  Interface page's eight rows are all deliberate additions to KOTOR 2:
  - Menu width (`display.menu_width`): Fill the screen, Up to 16:9 or 4:3.
  - Maintain image aspect ratio (`display.image_aspect`).
  - Text size (`display.small_fonts`): KOTOR 2's "Use Small Fonts", which
    KOTOR 2 sets in its ini file alone.
  - Text scale (`display.text_scale`): 80% to 150% in steps of 10%. KOTOR
    2 has no free text scale. 100% is KOTOR 2's size and the default. The
    scale multiplies the text size everywhere kjk draws interface text:
    the menus, the HUD, the status summaries and notifications, the area
    transition panel, the conversation's line and replies, the bark
    bubble and the floating words. `draw::Sizing` holds the multiplier
    (`Sizing::scale`) inside its text size, and nothing outside
    `ui::draw` reads KOTOR 2's text size without it. The boxes that KOTOR
    2 sizes from its text size grow with the scale: the message box, the
    datapad box, the status summary, the option list rows and the
    transition panel. A layout is read again when the text size changes,
    so that the rows fitted to it are fitted anew.
    KOTOR 2 picks its text size and its "a" or "b" font sheets by the
    window's width alone. A 3440 × 1440 window then draws text twice its
    size, where a 2560 × 1440 window draws it 1.5 times its size, and the
    menus look cramped in the wider window. kjk picks both by the width of
    a 16:9 window of the same height whenever the window is wider than
    16:9 (`draw::sized_width`). The screens then look the same in every
    window from 4:3 to 32:9 of one height. This is a deliberate change
    from KOTOR 2. A window of 16:9 or narrower is sized as KOTOR 2 sizes
    it.
  - Notifications in the corner (`display.corner_notices`).
  - Target block at the top centre (`display.target_top`).
  - Frame rate limit (`display.frame_limit`): Off, 30, 60, 90, 120, 144,
    165 or 240 frames per second. KOTOR 2 has no frame rate limit, and it
    starts off. A rate written in the settings file by hand, such as 75,
    limits the game too. The row shows it, and steps from it to the
    nearest listed rate. The game holds each frame until its time comes
    (`game::display::pace`), in play and while any menu is open, so the
    GPU and the CPU rest between frames. With V-Sync on as well, the lower
    of the two rates holds. The sim keeps its own clock, so the limit never
    changes what the sim does.
  - Join nearby conversations (`game.join_talks`, on while unset). In
    co-op, a player with it on joins a conversation the main character's
    player starts when they stand within 10 meters, can see it, and are
    free (`DIALOGUE.md`, "Joining nearby"). The player's game tells the
    host as the option changes and each time it joins.
  - Two safety ceilings apply to a game with a window (issue 318). When
    V-Sync is off and the limit is Off, play is held to 240 frames per
    second. While a screen is open or the window is in the background, the
    game draws at most 60 frames per second, or the player's limit when it
    is lower. A graphics card that runs flat out with no rest can make a
    weak power supply switch the whole computer off. The benchmark turns
    the ceilings off with `KJK_UNCAPPED=1`, because it measures how fast
    the game can draw.

  The page's Default button puts all seven back to kjk's defaults
  (`settings::page_keys`).
- The Reticle Settings page (`options_reticle`) is kjk's own. The camera
  page's Reticle Settings button opens it. It is a list on the Feedback
  page's layout, with a Default button that puts back its defaults. Its
  first row turns Interaction Stepping on or off. Six rows of the
  interaction reticle, its look and the off-screen arrow follow. Each row after
  them says whether the crosshair shows for what the player's character
  uses (`play_view::Hands`, `ui::draw::RETICLES`):
  - Interaction Stepping (`display.interaction_stepping`): it starts on,
    and an unset setting counts as on (`draw::interaction_stepping`). On,
    Swap to previous and next interaction step past the target's
    interactions to other objects ("Targeting and use", "The block"). Off,
    they only move through the target's own interactions and go round
    again, as in v0.25.0. With no target, they do nothing. The mouse wheel
    always works as these keys do with the option off, and it never steps
    to another object or, locked on, to another enemy.
    A revision 1 settings file saved it off, and its first load drops that
    value (`camera_tune::retire_old_defaults`, `MOVEMENT.md`).
  - Interaction reticle on non-enemies (`display.interact_reticle`): the
    reticle round a target that is not hostile ("Targeting and use",
    "The reticle"). It starts on, and an unset setting counts as on
    (`draw::interact_reticle`). Off, no door, container, corpse or
    character the player may talk to has a reticle. Their target block
    still shows.
  - Vanilla Reticle Appearance With Non-enemies
    (`display.vanilla_reticle`): the reticle round a target that is not
    hostile keeps the games' look. It starts on, and an unset setting
    counts as on (`draw::vanilla_reticle`). Off, the reticle is replaced
    by a blue glow round the target's outline ("The target glow"). The
    row does nothing while the reticle row above is off.
  - Off-screen interactable arrow indicator on non-enemies
    (`display.offscreen_arrow`): the small blue arrow that points to a
    target off the screen that is not hostile ("Targeting and use", "The
    off-screen arrow"). It starts on, and an unset setting counts as on
    (`draw::offscreen_arrow`). It shows only while the reticle row is on,
    with the games' look or the glow.
  - Reticle on enemies (`display.enemy_reticle`): a hostile
    target has the reticle too, in red. It starts off.
  - Enemy reticle style (`display.enemy_reticle_style`): how a hostile
    target's reticle is drawn (`draw::enemy_reticle_style`). Vanilla, the
    default, is the games' combat reticle. Glow replaces it with a red glow
    round the target's outline ("The target glow"). Dot draws the
    crosshair's dot on the enemy's chest with a thin white ring round it.
    The style is used whenever an enemy has a reticle: while the row above
    is on, and always on the enemy locked onto ("Lock-on").
  - Off-screen interactable arrow indicator on enemies
    (`display.enemy_offscreen_arrow`): the arrow for a hostile target off
    the screen, in red. It starts off. It shows only while the enemy
    reticle row is on.
  - Reticle when weapons are away (`display.reticle.away`, off). A
    Force power used with the weapons away follows this row too.
  - Reticle using melee (`display.reticle.melee`, off): a lightsaber,
    a sword, a stun baton or the fists readied.
  - Reticle using blaster hipfire (`display.reticle.blaster`, on): the
    blaster's own reticle while it is not aimed down its sights. Off,
    no crosshair shows with a blaster.
  - Reticle using blaster ADS (`display.reticle.blaster_ads`, on): the
    blaster's reticle while it is aimed down its sights, from the moment
    the blaster starts to rise (`Shooting::aim`).
  - Reticle using Force powers (`display.reticle.force`, off): with a
    melee weapon or a blaster readied, while a power is under way (a
    channel, a busy hand, or the second after a power is paid for:
    `play_view::casting`).
  - Reticle using grenades (`display.reticle.grenade`, on): a grenade
    readied, to aim the throw by.
  A medpac, a stim, an energy shield or Security on a lock keeps the
  row of what the character held when it was used, as the camera does.
- The combat page (`options_sabers`, "Combat Options") is kjk's own. KOTOR
  2 has no such page. It was named "Saber Options" until the damage
  multipliers joined it. The gameplay page opens it from the unused reverse
  box, named "Combat" and drawn as a button, as the Camera page's is. The
  page is a list of option rows on the Feedback page's layout
  (`optfeedback`), as the Interface page is, with the Feedback page's
  description box, Default button and Close button. Its rows are all
  deliberate additions to KOTOR 2 (`docs/SABER-RULES.md` sections 12 and
  13):
  - Combat rules (`game.saber_rules`): a stepped row. Its values are Jedi
    Academy (`ja`, the default) and Advanced (`advanced`). A saved `mda` or
    `md` loads as `advanced` (`settings::retire_mda`). `kjk play
    --saber-rules` and `kjk host --saber-rules` hold other rules for one
    run, unsaved, until the page changes them. The rules are fixed for a
    session. The host takes them from the settings when its world is made
    or loaded from the main menu, and keeps them through module changes and
    saves loaded in play. A change of the setting applies to the next
    session. While a session runs, in solo play and in co-op, the row shows
    the session's rules and is greyed. Its description first says "The
    combat rules are chosen before a game starts. Change them from the main
    menu.", and then gives the rules' own description. A guest plays by the
    host's rules, from its snapshots. Advanced needs no Movie Duels.
  - Movie Duels stances (a setting of its own): whether characters stand,
    walk and block in Movie Duels' stances under the Advanced rules. It is
    greyed without Movie Duels installed and while a session runs. In
    co-op, every player needs Movie Duels only when the host has it on.
  - Overhead Stamina bars (`game.duel_bars`, off).
  - Unblockable warning (`game.duel_warning`, off, as Movie Duels has it).
  - Perfect block slow motion (`game.duel_slow_motion`, on). It slows time
    after the player's own perfect blocks alone (`settings::DuelOptions`).
  - Hilt (`saber.hilt.single`) and Double-bladed hilt
    (`saber.hilt.double`): stepped rows. They step through the hilts
    KOTOR's single-bladed and double-bladed lightsabers are drawn with.
    The values are KOTOR's own (unset, the default), Jedi Academy's
    (`single_1`, `dual_1`) and a few of Movie Duels': Luke, Obi-Wan,
    Vader, Ahsoka, Dooku and the Darksaber for the hilt, and Bastila's,
    Maul's, an Inquisitor's and Cal Kestis's for the double-bladed hilt
    (`docs/COMBAT.md`).
  - Damage taken by party (`game.damage_party`) and Damage taken by
    enemies (`game.damage_enemies`): the last two rows, stepped from 10% to
    100% in steps of 10%, then to 800% in steps of 50%. Both are 100% by
    default. Each row has KOTOR 2's minus and plus arrows at its ends, as
    the Advanced Graphics page's stepped options have. A click on the minus
    arrow steps the value down, and a click on the plus arrow or on the
    rest of the row steps it up (`paint::Row::arrows`). Each multiplies the damage of every hit on a party member, or
    on any other character (`sim::combat::damage::Taken`). The story's
    staged blows and deaths are never multiplied. A new or loaded game
    takes the values the settings have then, and the world keeps them in
    its snapshot, so a module change, a save and a replay keep them too. In
    co-op, the host's values apply. A headless run has no settings and
    plays at 100%.

  The hilts are read when a run loads. A hilt the install lacks leaves
  KOTOR's, and the run's notes say why. The page's Default button puts all
  the rows back to their defaults (`settings::page_keys`). A saved
  `game.duel_stances`, the retired setting that once turned Movie Duels'
  stances on, is dropped when the settings load
  (`settings::retire_duel_stances`).

  Movie Duels' choices are offered only with Movie Duels installed beside
  Jedi Academy (`ViewModel::movie_duels`, from `settings::movie_duels`;
  `docs/VFS.md`). kjk's rules need none of its files, and this is out of
  respect for its makers. Without it, the Movie Duels stances row is
  greyed, the two hilt rows step through KOTOR's and Jedi Academy's hilts
  alone, and a saved Movie Duels hilt shows KOTOR's. The description of the
  stances row then begins with "Needs Movie Duels installed beside Jedi
  Academy.", and the description of each hilt row begins with "Movie Duels'
  hilts need Movie Duels installed beside Jedi Academy." When Movie Duels'
  archives are there but none holds its stances or its hilts
  (`ViewModel::movie_duels_incomplete`, `vfs::MovieDuels::Incomplete`),
  the rows are greyed the same way, and each description begins with
  "Movie Duels is missing some of its files. Reinstall Movie Duels to use
  its stances and hilts." A greyed row can
  still be pointed at, so its description shows. Activating it does
  nothing. A guest plays by the host's rules either way. `kjk gui screen`
  draws a page with the saved settings (`KJK_SETTINGS` names another file)
  and the install found (`KJK_JA`).
- The combat arena's panel (`ui::screens::arena_panel`), in every arena but
  the floors stage: under the HUD's minimap in the HUD's frame, KOTOR 2's
  rounded rim (its option buttons' `uibit_brdr_16wc`/`16we`) in the
  campaign's colour over a dark fill, "COMBAT DEBUG", then a row per key
  (the key in the highlight colour, what it does, its state at the right:
  the foe F3 calls in, god mode bright when on).
The equip page: a slot chosen lists what the party carries that fits it,
after "None" (with KOTOR's slashed circle, `inone`, as its icon) and, on a
line of its own, what the slot holds marked "(Equipped)" (choosing that
row changes nothing; the list's rows grow to their text, `ListView::fit`
with `pick`). As in KOTOR 2, the slot under the pointer (or the pad's
cursor) is named in the bar above the list (`LBL_SLOTNAME`), and while no
slot is chosen the list shows what that slot can equip, never the whole
inventory; it stays when the pointer leaves the slots, so it can be
scrolled, and is empty until a slot has been looked at; Escape (a pad's B) with a slot's list open goes back to the slots, as
the page's Back button does there, and leaves the menu open; on the slots it
closes the menu, as Close does (`equip_back_key_returns_to_slots`). Equip wears the chosen one on the member the bar's portraits bring up
(`GameAction::Equip { who, .. }` → `Action::EquipOn`) when the bar marks
it dressed (`MemberView::dresses`): the seat's own body, and for the host
the companions nobody plays. A guest's party starts with its body
(`cast::party_of`). TSL's second weapon set shows in both games (KOTOR's
own screen has one set: a remaster liberty, `WORLD-STATE.md`): its two
slots (`BTN_INV_WEAP_R2`, `…L2`; "Config 2" in the layout) list what the
first set's hands take and wear it in slots 18 and 19, and Switch Weapons
(`BTN_SWAPWEAPONS`) exchanges the sets of the member shown
(`GameAction::SwitchWeapons` → `Action::SwitchWeaponsOn`), greyed for one
this player does not dress. With a pad, X on the slots presses Switch
Weapons, and in a slot's list A wears the item the cursor is on, as X
does (`Page::activates_primary`). The swap key (B; TSL's own is H, the
holster's here) swap the seat's body's sets (`Action::SwitchWeapons`,
`game::weapon_set_view`), a second apart at the least as TSL's client
keeps them. Level Up opens the level-up screen
for the member shown, in its class (a companion's from its template), and
Auto Level Up beside it takes that level with the game's picks at once
(`Classes::auto`, `CharacterView::auto_level`); both show for one this
player dresses that may take a level (`MemberView::may_level`). The
inventory page lists the party's items and credits (the snapshot's goods);
Use Item uses the chosen one on the member shown (`GameAction::UseItem` →
`Action::UseItem`, wire 25, its target the member itself), lit when that
member may use it on itself (`Owned::usable`: carried, worn in no slot, a
spell that is no hostile one, for its race: `sim::script::items::spell_for`,
the host's own rule) and this player dresses it; greyed otherwise (a
grenade, a droid's repair kit for a human). The host takes one use from the
party's goods and casts the item's spell at once (its impact script:
`k_sup_healing` heals the user; without one, the item's button's own
use), or tells why not ("That cannot be used now.").

What a character wears on its head is drawn as reone draws a mask: the
head slot item's model (`itemclass` and its `ModelVariation`, as a
weapon's) hung on the head model's `gogglehook` (`viewer::hang_headgear`),
for creatures as their templates dress them, disguises, and the seats'
bodies (`wardrobe`). The head slot carries an eye in its top right corner
(`BTN_HEADGEAR`, a remaster liberty: KOTOR always draws headgear), shown
while something is worn there: a click hides or shows the member's
headgear, its tip saying which ("Hide headgear", "Show headgear"). The
choice is drawing only (the item stays worn, its properties count) and the
player's own: a setting by the character (`headgear.hidden.seat<n>` for a
seat's, `headgear.hidden.<tag>` for a companion's, `game::headgear`), kept
in their settings file, so another player in co-op still sees it.

An item's description, wherever a screen shows one (equip, inventory,
store, workbench, upgrade bench: `game::character::described`), begins
with what a character needs to use the item (`ItemLook::requirements`),
as both games' executables write it. Each kind of requirement has a
heading from the talk table, then a line for each requirement, then a
blank line.

- "Feats Required" (both games) names the feats the base item requires
  (`baseitems.2da` `reqfeat0` to `reqfeat4`), then the feats of the item's
  feat limitation properties (`itempropdef.2da` row 57). An armour names
  only the highest armour proficiency its base item requires, so heavy
  armour shows "Armor Proficiency -  Heavy" and not Light or Medium. A
  feat name's colon becomes " - ", and the space after the colon stays,
  as in both games.
- KOTOR 2 writes "Attributes Required" before the feats, a line such as
  "Minimum Constitution: 12" for each attribute limitation (row 69, the
  minimum read from `iprp_attribcost.2da`). Its implants need these, not
  feats.
- KOTOR 2 writes "Gender Required", "Race Required" and "Useable By"
  after the feats, for the gender, subrace and companion limitations
  (rows 60, 61 and 62). A companion limitation of row 0 names the player.

Grenades, lightsaber crystals and KOTOR 2's rockets (`itemtype` 6, 46
and 49) list no requirements. The limitation properties listed as
requirements are not listed again among the stats. In TSL, once Bao-Dur
has been met (his influence set: `Screens::bao_dur_met`, KJKS 65), one of
the base items he cannot equip (the Jedi robes, the armoured flight suit,
the Zeison Sha armour, and a sonic grenade, QUIRKS.md Q-0266) then has
"Cannot Equip:" and "Bao-Dur" then a blank line, as TSL's executable
writes it (`sim::cannot_equip`). The stats follow, then the UTI's
`DescIdentified`.


The story's progress (`docs/WORLD-STATE.md`) rides in the snapshot
(`sim::Progress`: the journal and the party's XP):

- the journal page lists the quests, the latest updated first, each by
  name with the text of the entry reached (`global.jrl`, from the level's
  library); a quest whose entry ends it counts 1; the pad's triggers step
  its sort, by time, by name or by planet, round, as they step the
  Abilities page's Skills, Powers and Feats;
- the character page's Stance (ours, a copy of Close beside it, as far as
  the member's view reaches; `pages::Character`). It shows the stance set
  the member stands in, or the one it waits for, read from the snapshot
  (`CharacterView::stance`). It shows "Stance: Default" while the member
  stands in no set. A press steps the member's saved pick through its
  row's set (`data/duel_stances.toml`) and every skeleton offered
  (`ViewModel::stances`). The pick is kept in the player's settings as
  `saber.stance.<who>` (`CharacterView::stance_setting`, the headgear's
  `who`), and the game sends it to the host (`stance_sets::wishes`,
  `docs/SKELETON.md`). Its tip says what it is. Unless the session plays
  by the Advanced rules with Movie Duels' stances and its level has stance sets, it is greyed, a press does
  nothing, and its tip says "Stances come from Movie Duels. Turn on the
  Movie Duels stances setting to use them." It
  is hidden for a member the choice cannot be kept for, and for a member
  this player may not pick for (a guest picks only for its own
  character);
- the character page shows each ability score as items and effects leave
  it. The score and its modifier are gold when items and effects raise
  the character's own score, red when they lower it, and the plain green
  otherwise (KOTOR 2's `CSWGuiInGameCharacter::SetLabelBonusPenaltyColour`);
- the skills page shows the chosen skill's own ranks, its bonus and its
  total, as KOTOR 2's does (`CSWGuiInGameAbilities::OnEnterSkill`). The
  total is the skill's `GetSkillRank` (`CharacterView::skill_totals`): the
  ranks plus what items, effects and feats add and the key ability's
  modifier. The bonus is the total less the ranks, coloured as the
  character page colours a score. The rows are named "Skill Rank",
  "Bonus" and "Total Rank", as KOTOR 2's executable names them for its
  skills. Its layout's own words there, "Base Cost" and "Dark Side", are
  the powers' rows;
- the character page shows the XP and what the next level asks, and Level
  Up while the character may take one: it opens the level-up screen, whose
  Finish sends its class (the one made in creation, else Soldier), ability
  and skill ranks, feats and powers to the host
  (`GameAction::LevelUp` → `sim::action::Action::LevelUpOn`); the host picks
  the feats and powers left unpicked, checks the level and takes it;
  - the level-up screen shows the character's own ability scores and skill
    ranks, without what its items and effects add, and counts its skill
    points from its own Intelligence (`CharacterView::own_abilities`). The
    host takes the level from those, as TSL's executable does (its
    level-up counts the skill points from the base Intelligence). A
    skill's cap counts only its own ranks, so a character with Gear Head
    or an item that adds Repair can still buy Repair ranks up to the level
    + 3;
  - a feat or power whose prerequisite is another pick of the same level
    opens once that pick is made (`PicksView::feat_needs`, `power_needs`).
    TSL's executable reads a prerequisite from the level's own picks too.
    Dropping a pick drops the picks that need it;
  - a level the host refuses is told in a message box over the screen
    open, with the reason (`sim::levels::Refusal`, `loot::level_refused`);
- the HUD shows the level-up mark (`LBL_LEVELUP<n>`) over each portrait
  whose member may take a level, and the menu bar's portraits show it too
  (`MemberView::may_level`, by the rule of `dresses`): as KOTOR 1 draws
  it, the campaign's yellow arrow (not the skin's
  recolouring) over, on the HUD, KOTOR's half-clear black backing
  (`LBL_LVLUPBG<n>`,
  taken from the campaign's own HUD layout where KOTOR 2's has none),
  its alpha pulsing 1 to
  0.4 and back, 0.75 s each way, as KOTOR's pulsing borders do
  (`hud::backed`, `ControlState::pulsing`, `Stack::pulsing`); the
  status icons (`LBL_JOURNAL`, `LBL_CASH`, `LBL_PLOTXP`, `LBL_ITEMRCVD`,
  `LBL_ITEMLOST`, `LBL_LIGHTSHIFT`, `LBL_DARKSHIFT`) for 4 s with the
  status summary that told them, and the feedback log the game's "Journal
  Updated:" with the quest's name and "Experience Points Gained: N"
  (`game::progress`, `loot::words`);
- a kill's XP floats over its dead as KOTOR's does: "XP 25" (the talk
  table's "XP" and the XP) in magenta (0.95, 0, 0.85), `fnt_d16x16`
  ringed in black, centred 32 pixels over its head's node and following
  it, fading out evenly over 3 s; a newer one over the same creature
  stands under the older. The sim keeps the party's kills of the last
  3 s in the snapshot (`Progress::kills`, every player sees them;
  `game::floaty_view`, `ui::screens::floaty`). A script's
  `DisplayFeedBackText` floats the same way for 5 s (`Progress::feedback`:
  its `feedbacktext.2da` line, "Resisted", "Immune", "Saved" over a Force
  power's target; "BAD STRREF" for a row without one), in white [verify
  KOTOR's colour].
- while the Advanced combat rules are played (`game::duel_view`, rulebook
  "Stamina Bars"), the Stamina bar of every character who blocks (one with
  a melee weapon in hand; a blaster, a stun baton and bare fists have
  none). The bar is green in four shades, from darkest green at
  the lowest band to bright green at the highest, and flashes when little
  is left. It wears KOTOR 2's
  portrait bar art, the vitality bar's own (its layout's `PB_VIT1`
  progress art, `uibit_bar_vp_p`: a framed bar rounded at one end over a
  third-clear inside): its backing in the layout's border colour (as the
  skin recolours it), then the bar's colour over its share, the art cut to
  the share rather than squeezed (`hud::meter`, `BarArt`). The player's own
  stands upright left of its portrait's vitality bar, as tall and
  level with its frame but 7 pixels wide to its 12, filling up from the
  bottom (`hud::duel_bars`, `HudView::duel`). Its width and the gap beside
  the vitality bar are stretched as the HUD's layout is stretched down
  (`hud::place`), so it keeps its shape in every window. With
  "Overhead Stamina bars" on, each living enemy that is in combat with
  the player or the party, or that the player has targeted, has two
  bars over its head, never a companion, a neutral or a civilian
  (`duel_view::Fight`). Each is the art turned a quarter, 60 by 6 pixels,
  filling rightward, in the vitality bar's art, sloped at its top corners
  (`floaty::OverheadArt`). The red health bar stands one pixel over the
  Stamina bar. The Stamina bar stands 4 pixels over a point 0.05 m over
  the top of the character's drawn head: its head hit-location node as
  posed, plus how far that model's top stands over the node at rest. The
  bars follow the head when it leans, swings low or lies down, and their
  height eases towards it in about 0.08 s. A body with no head node (a
  droid) has the point 0.05 m over the top of its body and head models at the scale it is drawn at, not
  counting what it holds (`duel_view::anchor`). They are faded out from 10 to 25 m
  (`ui::screens::floaty::bars`, `ViewModel::overhead`). They are placed
  with the frame's camera, in the floating words' layer
  (`ui_view::float_layers`). The Stamina bars are kjk's own: KOTOR 2's HUD
  has none, and none show under Jedi Academy's rules.
  With "Unblockable
  warning" on, a character swinging what only a perfect block stops
  (`Duel::warn`) wears a red shell, as the stealth field's
  (`stealth_view::follow`), never the player's own, nor one in stealth,
  nor during the player's conversation. With "Perfect block slow motion"
  on, in a game played alone, the player's own perfect block slows the host's clock a moment (`sim_host::Slowed`, rulebook "Perfect-
  Block Slow Motion"); a session of more than one player never slows.
- a script's message box of pages (`ui::screens::message::Pages`, the
  `confirm` layout, no cancel, OK turning the page): KOTOR's tutorial
  window (`ShowTutorialWindow`: the row's `Message_PC0` to `2`; its icon
  not drawn [verify]; off with the "Tutorial Popups" option,
  `feedback.tutorials`, on by default, kept in the settings file: the
  feedback page's list that holds it in KOTOR stays greyed here) and
  TSL's datapad (`DisplayDatapad`: the item's `DescIdentified`). KOTOR
  pauses under both; here the world goes on (a pause is a player's own).
  `ui script tutorial 51`, `ui script datapad qu_fakewill` open them.
- The action bar (`sim::combat::bar`, `game::bar_view`,
  `ui::screens::hud`). The HUD draws the action bar of the character the
  player controls where KOTOR draws its action columns. It shows six slots
  while the keys play, and the slots after the sixth up to the last one
  that holds something (the bar has ten). While a pad plays it shows the
  slots the pad's bindings reach (`pad::PadMap::reaches`,
  `BarSlot::unreached`), slots 1 to 8 by default: slots 1 to 4, the main
  set, in a cross like the face buttons, and 5 to 8, the second set, in a
  cross `SMALL_SET` (0.55) the size at its bottom right, their bottoms
  level (`screens::hud::two_sets`). A slot 9 or 10 bound to a pad
  button stands after them, as small; with Second set unbound, 5 to 8
  are left out. With the chord modifier unbound, the slots whose chords
  are on it (1 to 4, and 5 to 8 through Second set's, where Second set is
  bound) stay, as a modifier bound again will reach them, with no button
  and no tag, as none fires them yet; the action bar setup page shows
  them the same. Probe `the chord modifier unbound leaves its slots
  shown`. What a slot left out holds is kept. Each slot of the two
  sets shows its face button alone, and each set one tag of the buttons
  its slots share, centred over its cross: LB by slots 1 to 4, LB + RB by
  5 to 8, as bound (`hud::set_tags`, `action_bar::heads_of`); the tag
  goes round and grows and shrinks with its set through the swap, never
  under `SET_TAG_LEAST`. A slot's key that fires what it holds (a
  medpac's, a mine's) is drawn as ever. This is the look chosen; one switch,
  `hud::HUD_BADGES`, keeps the other: `PerSlot` draws each slot's whole
  chord instead. At rest each set's tag and face buttons are drawn
  a little faint (`LIT_REST`, 70%); while the chord modifier is held the
  main set's rise to full and a little larger (`LIT_SCALE`, 1.08,
  centred), and while Second set is held the second set's instead
  (`HudView::set_lit`, over `SET_LIT_MS`, 80 ms). The slots' pictures and
  frames are never faded. The small set (5 to 8 at rest, 1 to 4
  swapped) shows no buttons on its slots, neither face buttons nor an
  item's fire button: its tag alone tells how to reach it. Each set's
  fade out as it shrinks and in as it grows, with the swap's progress
  (`HudView::set_swap`), so a swap turned back turns them back too
  (`hud::SMALL_SET_GLYPHS`, false; true shows them on both). The small
  set's slot frames are dimmer too, at 45% of the large set's opacity
  (`hud::SMALL_SET_RIM`, 1.0 turns it off, `Look::rim`), their pictures
  as bright as ever; through the swap each set's frames follow its
  progress, the growing set's brightening and the shrinking set's
  dimming, and turn back with it. Slots 9 and 10, always small and never
  swapped, are always as dim; the keys keep every frame. Probe `the small
  set's frames are dimmer and follow the swap, and slots 9 and 10 are as
  dim`. A small slot's picture (the small set's, and slots 9 and 10's) is
  scaled about its middle to stand at least `hud::SMALL_ART_MARGIN` (3
  layout pixels) inside its frame (`hud::fit_inside`), since the frame's
  edge keeps its thickness as the slot shrinks and art drawn to its
  picture's sides (Force Pull's arrow) crossed it; through the swap the
  margin grows with the shrinking, so a large slot's picture is as ever.
  Probe `a small slot's picture is scaled to stand inside its frame`.
  Slots 9 and 10 belong to no set, so on a controller each has its whole
  chord (as "[LB][RS]") over it instead of in it (`hud::extra_tags`), as
  tall as the set tags at their least (`SET_TAG_LEAST`), centred over the
  slot and reaching past its sides; one that would cover a set's slot
  moves right of it, and one that would touch the one before it stands a
  row higher (`EXTRA_ROWS`, then to the right). With the chord modifier
  held, a slot of the main set lights only where its own chord is on the
  modifier (one bound apart, on LT or alone, stays at rest), and so does
  the main set's tag and a tag of slot 9 or 10, also with the main set's
  slots bound apart (`hud::slot_lit`, `hud::extra_tag_lit`). Probe
  `hud_bound_apart_lit`. "On the modifier" is wherever the chord
  modifier is bound (`hud::modifier_name`): moved to LT, LT held lights
  the main set ("LT + A"), and a chord on LB no longer does (probe
  `pad_hud_lit_moved_modifier`). A
  trial behind one switch, `hud::HUD_CHORD_LIT`.
  Second set's chord
  (LB with RB held by default, `Action::SecondSet`, `pad::SECOND_SET`)
  held, A, B, X and Y use slots 5 to 8 at once, on their press. LB with
  RB let go within the Hold Time with no face button is Next feat; held
  longer with none, letting go does nothing; once a slot is used, letting
  go never changes the feat. RB pressed first, then LB within the Hold
  Time, is the same chord; LB pressed after that (the wheel open) is not.
  Probe `LB with RB: Next feat on a tap, slots 5 to 8 held` drives each
  case at the default, shortest and longest Hold Time. Once Second set has
  been held for the Hold Time, the two sets go round each other on an orbit
  and change places and sizes (`SET_SWAP_MS`, 220 ms, eased in and out,
  `eased`); letting go swaps them back, and a swap turned back part way
  goes back from where it stands. Play never waits for it: the slots act
  on the press. There is no reduced motion setting for it to cross-fade
  under. Each slot shows the icon
  of the power, feat attack, item or mode in it, and its key or chord (`Action bar slot 1` to `10` in the
  key map; 1 to 9 and 0, and LB with A, B, X or Y, and LB + RB with them, on a pad). An item kind's slot
  also shows the uses left of the item it uses now. A slot the character
  cannot use now is drawn grey and at 45% opacity: too few Force points, no
  item of that kind left, or a feat attack the weapon in hand cannot make.
  An empty slot shows only its frame and its key. A slot whose item kind
  has two or more different items carried shows a stack of frames behind
  its icon. The grenades' slot is lit while a grenade is readied. A slot
  contains a Force power, a feat attack, mines, stealth mode, or one kind of item (medpacs,
  stims, energy shields or grenades). A change to the bar is a player
  action sent to the host (`Action::Bar`, wire 65), and the bar is kept on
  the character sheet, so it is saved and travels in snapshots. Not
  KOTOR's: its action columns are picked from with the mouse.
- TSL's Forms have no HUD column. The next-Form key (V, `Next Form` in the
  key map) puts the next Form the character knows in use at once, with no
  action and no cost, in a fight too (`Action::Form`, wire 47;
  `game::form_view`). The game's line for it ("{Shii-Cho} Determination
  Initiated" …, 124098 to 124108) tells it in the feedback log
  (`sim::combat::forms`, `docs/COMBAT.md`). [verify] KOTOR 2 keeps its
  stance column fixed on the HUD.
- The feat attack in use shows only on a bar slot that holds it. The
  next-feat key (T, LB with RB tapped on a pad, `Next feat attack` in
  the key map) moves on the feat attack the weapon in hand makes
  (`Action::NextFeat`, wire 57; `game::feat_view`), and a label over that
  slot names it. With no feat attack on the bar, the HUD shows no sign of
  the change. [verify] KOTOR 2 picks from the column's list with the mouse
  and shows that line 4 s on the HUD.
- The item slots (`game::pick_view`, `sim::combat::picks`). Hold the key of
  a slot that holds an item kind and turn the mouse wheel to move through
  the items of that kind the character carries (`Action::PickItem`, wire
  58). On a pad, hold the slot's chord and press the D-pad's left or right.
  A label over the slot names each item with its uses left, counted as
  they are now, so it counts down as one is used while it shows. On a
  pad, where the slots stand in crosses, the label stands over the cross
  the slot is in and its tag (over the large set, which Second set held
  swaps to slots 5 to 8), centred on the slot, so it covers no slot
  (`hud::label_spot`). Letting go after moving uses nothing. A kind is used on the press when the
  character carries one item of the kind, and on the let-go when it
  carries more.
- Readied grenades (`sim::world::movement::ready_grenades`,
  `Action::Grenade`, wire 67). A grenade slot's key, or the grenades' entry
  on the wheel, readies the grenade the slot uses. A grenade picked from
  the wheel's arc is readied too. Readying holsters the weapon drawn, and
  the character holds the grenade in the right hand in the first pose of
  KOTOR's `throwgren`. JA's `thermal/select` sound plays as the grenade is
  readied. While a grenade is readied, the attack button (the left mouse
  button, RT on a pad) charges and throws it, and the grenade in the hand
  glows yellow from the start of the charge. The other attack button (the
  right mouse button, LT on a pad) puts it away. Neither reaches the
  weapon. Choosing grenades again also puts it away. So do the holster key,
  switching weapon sets, and using a Force power, a feat attack, another
  item kind, mines or stealth mode. The grenade is put away when the
  character has no grenade left or goes down, when no seat plays the body
  any more, while a conversation holds the world or the player restrict
  mode is on, and when a movie starts. After a throw, and after every way
  of putting it away but the holster key, a going down and a change of
  leader, the character draws the weapon again if readying holstered it
  (`Pack::redraw`).
- Block on a pad (LB by default, the chord modifier alone) stays held
  through every LB chord: a bar slot, Switch weapons, Solo, Form,
  Free look, the saber style, Quick save, Ready, the kick, the
  feat attack, a call's answers and a mod's chords (`pad::Pressed`): only
  letting go of LB ends it. What the chord makes the
  character do that cannot be done while blocking takes the guard down only
  while it plays: a power whose cast puts the hand out, a kick, a swap to a
  blaster (which blocks nothing); the character blocks again on the first
  tick after, while LB is still held, with no new press. The keyboard's
  Block (the right mouse button by default) has no chords and never
  dropped this way.
- Free look (`Action::Orbit`, `orbit`) is named so everywhere: "Free look
  (hold)" on the Bindings lists, "Free look" on the Layout callouts
  ("With LB, hold: Free look"). The keys keep the old second key for it
  (`Action::FreeLook`, `free_look`), as a key binds one action alone,
  named "Free look (second key)" so that no list has two rows called
  Free look; an older file's `key.free_look` loads as before. The
  controller has no such row (`PAD_UNSHOWN`): an older file's
  `pad.free_look` (and a saved preset's) loads as one more of Free
  look's buttons, within the three a binding has, and leaves the file
  (`settings::pad_unshown`). Probe `Free look's old second key on the
  controller`.
- Following while watching on a pad (`pad::SPECTATING_ONLY`): while the
  seat watches (its own body down or none, `dialogue_view::Watching`),
  the D-pad's right follows the next party member (Follow, "Follow the
  next (watching)") and its left the previous one (Follow previous,
  `follow_previous`, "Follow the previous (watching)", no key by default),
  wrapping round (`play_view::follow_keys`). They share those buttons with
  Swap to next and previous interaction (`settings::SHARES`: no clash, no
  question when one is bound there), which act only while the seat plays a
  body; the two of a pair never both act, on a pad or the keys. Follow has
  no LB chord any more. The Layout tab's callouts add a line after the
  power wheel's, in the chord modifier's faint words' colour as the "With
  LB:" lines are, not the wheel's lavender (`pad_diagram::SPECTATING`,
  `laid`): "While spectating: Follow next" on the D-pad's right and
  "While spectating: Follow previous" on its left
  (`key_mapping::SPECTATING_WORDS`, `pad_presets::spectating_lines`;
  "Spectating:" where the drawing shortens its words), and their Tap rows
  name the interaction swaps alone. Probe `the spectating lines are faint,
  not the wheel's colour`. Probe `D-pad left and right follow while spectating`.
  While the seat watches, a line at the bottom of the screen teaches it
  (`ViewModel::follow_prompt`, `play_view::follow_prompt`,
  `Painter::follow_prompt`, drawn by `hud_layer` with its middle 80% of
  the way down, `FOLLOW_DOWN`, over the HUD's bottom row and on a dark
  plate): "[D-pad left]  Following: <name>  [D-pad right]", the buttons
  as the pictures of the pad's kind (the hint bar's, `icons::pad_texture`),
  wherever Follow previous and Follow are bound (a hold with "(hold)"
  after its pictures, as the other prompts name one; probe `the follow
  line names a hold`),
  and with the keys playing their keys' names; a side bound to nothing
  on that device is left out. A press lights its side for a moment, as
  the controller menu's pagers do (`section_filter::PRESS_SECONDS`): its
  pictures pop larger and are tinted toward the highlight colour on a
  glow of it (`paint::FOLLOW_GLOW`, `FOLLOW_TINT`); a key's name is lit.
  It never shows while the seat plays a body or a screen is open. Probe
  `the follow line while spectating`.
- A button with a tap and a hold (Select: Equipment, held the Map; RB:
  Kick, held the power wheel; Use with Security offered) taps when let go
  before the Hold Time and holds once held for it. Let go on the very
  frame the Hold Time is reached, it taps, as the menus take such a
  press (`Pressed::press`, `Down::crossed`): the hold never acted, as
  the button is up.
- On a screen the pad's Menu presses its OK, Done or Accept (`Screen::accept`,
  `ACCEPTS`; the hint bar names it), so on a question it answers as OK
  does: Swap on the Swap or Replace question. The one exception is the
  in-game menu's "Do you really want to quit?" (`options_in_game::Quit`):
  there Menu cancels, as Back does, and its hint says Cancel, so a press
  of Menu never quits the game. Probe `pad_quit_menu_cancels`.
- Quick load on a pad is a long hold (`pad::LONG_HOLD`): LB with Start
  held for 1.5 s by default (`pad::LONG_HOLD_MS`, one constant, apart from
  the Hold Time), beside Quick save's tap on LB with Start. Any chord
  Quick load is given is a hold (`PadMap::long_held`; the key entry binds
  it as one however briefly the button is held, and the Layout tab's
  picker offers it only on a hold's row). A tap shorter than the Hold Time
  quick saves as Start is let go; held past the Hold Time, a ring fills
  round Start's picture on a dark plate under the middle of the screen
  (60% down the HUD, `hud_layer::LONG_HOLD_DOWN`), LB's picture before it
  and "Quick load" after (`ui::vm::LongHoldView`, `Painter::long_hold`,
  the ring of the controller menu's hold of Y, `paint::ring`), from empty
  at the Hold Time to full at 1.5 s; Quick load then acts once and the
  ring goes. With no quick save yet, a quick load (the hold, or the
  key) says "There is no quick save yet." on screen, where "Game saved"
  and a refused quick save show, and in the feedback log
  (`save_view::no_quick_save`; probe `a quick load with no quick save
  says so on screen`). Let go sooner, nothing happens: no save, no load, and the
  ring goes at once. With Vibration on the pad holding rumbles while the
  ring fills, rising as the menu's hold of Y does (`pad::hold_rumble`),
  stops at once when let go, and pulses once as Quick load acts (the
  same pulse as the menu's hold of Y and its save)
  (`pad::long_hold_rumble`); with Vibration off it never rumbles. The
  Bindings list says "With LB, hold (long):" before Start's picture on
  Quick load's row, and the Layout tab's callout on Start "With LB: Quick
  save" and "With LB, hold (long): Quick load"
  (`key_mapping::LONG_HOLD`, `long_words`). The questions' result lines
  name it so too: "Quick load moves to RB (long hold)." (probe
  `pad_quick_load_long_words`). The keyboard's Quick load is
  a key press as before. Probes `long hold: Quick load on LB with
  Start`, `long hold rumble`, `long hold names`.
- The power wheel opening ticks the pad lightly (`pad::WHEEL_OPENED`: the
  weak motor alone at 0.15 for 40 ms, gentler than a cast's and a save's
  pulse), once, the frame it opens, any way it opens, on the pad whose
  button went down last (else every pad, `pad::felt_by`), with Vibration
  on and a pad in play;
  stepping through it and closing it have none (`pad::wheel_tick`). Probe
  `the power wheel ticks as it opens`.
- The power wheel (`game::wheel_view`, `ui::screens::wheel`). Holding
  `Power wheel` (F, RB held on a pad: a click of RB kicks; the pad's hold
  also works with LB held, through the block, while no chord binds LB with
  that button held, and the block stays up: `pad::THROUGH_BLOCK`; Kick on
  a button clicked alone, as RB is by default, comes through the same way; so
  do Lock on and Swap to previous and next
  interaction, on their buttons alone, clicked or held, the block kept up,
  where LB with that button does nothing else, a mod's action included (Leave a conversation and
  a join request's answers, which act only for a moment, do not count, but while a join request asks
  its answers' chords, Ready's and Quick save's, win there: `pad::MOMENT_ONLY`) (by default the kick on RB,
  Lock on on the right stick's click and the D-pad's left and right do); the controller's Layout panel shows them
  faintly on that row) opens one ring of everything
  the character can use that is not on its bar and not hidden
  (`bar::wheel`). An item kind stays on the wheel while the
  character carries any item of that kind, even when the kind is on the
  bar. The ring lists offensive powers, then defensive powers, then item
  kinds, then mines, stealth mode and feat attacks (`bar::Group`), with a small gap
  between groups. A power used on an enemy (`spells.2da` `hostilesetting`)
  is offensive, and every other power is defensive. The mouse or the right
  stick points at an entry, and letting go of the key uses it. A small dot
  shows where the pointer is. The centre of the wheel highlights nothing:
  a pointer closer than 0.08 of the screen's height, or the right stick
  pushed less than 30%, is in the centre, and letting go there does
  nothing. Moving back to the centre clears the highlight, so the player
  can open the wheel and back out. Each use joins a queue and is carried
  out after the ones before it, once the character has a free hand. A
  Force power or a mine pressed on the bar while the character is busy
  joins the same queue. Laying a mine stops a run: the movement keys move
  the character no more until the player lets go of them. The camera does not turn while the
  wheel is open. An item kind with two or more different items carried
  opens an outer arc that lists every item of that kind the character
  carries, and its entry shows a stack of frames behind it. The mines
  entry does the same when the party carries two or more kinds of mine
  kit (`sim::carried_mine_kits`). Its arc lists each kind with the number
  of kits of it, and opens on the kind the mine key lays now. Letting go on
  another kind sends `Action::PickMine`, waits for the snapshot to show the
  choice, and then lays that kind. The mines slot on the bar and the next
  lay keep the chosen kind until the party has none of it left. The mouse
  wheel, or Previous power and Next power on a pad (the D-pad's up and
  LB, and its down and LT, by default, `pad::WHEEL_ONLY`, `pad::PAD_MORE`),
  steps through the arc. Next power steps clockwise, round the ring as
  through an arc. Where the ring shows every entry (28 or fewer) and the
  highlighted entry has no arc, the steps move the highlight round the
  ring, from the top where none is highlighted, and put the pointer on
  the entry stepped to, so that it stays highlighted until the mouse or
  the stick moves (`Wheel::steer`). Each step that lands on another
  power ticks the pad that stepped (`pad::WHEEL_STEPPED`: the weak motor
  at 0.075 for 0.02 s, at most one each 60 ms, `WHEEL_STEP_EVERY`, and
  none for a step that changes nothing). LB in the open wheel steps back
  and does not block, and LT steps on and makes no alternate attack (in
  LT Block, where LT blocks, it still steps in the wheel). LB pressed
  within the Hold Time after RB is no step: it is the action bar's
  second set (below). While a pad
  plays and the arc shows two or more items, the buttons that step it
  stand beyond its ends (`screens::wheel::arc_ends`): Next power's past
  its clockwise end, the way it steps, and Previous power's past the
  other, each upright in the pad's own glyphs, with a narrow arrow (KOTOR's
  action arrow) between it and the end item pointing along the arc the
  way those buttons step. They follow the bindings as they change: a
  chord shows both its buttons, a held chord says "Hold" under them, and
  an end whose action is unbound shows nothing. The keys show none. The ring
  shows up to
  28 entries at once (`RING_SHOWN`) and grows with the number of entries.
  When the character has more than 28 entries, each notch of the mouse
  wheel turns the ring by one entry. On a pad, each press of Next power
  turns it on by one entry and each press of Previous power turns it back.
  On a pad the target's interaction is swapped in the open wheel by
  Previous interaction (wheel) and Next interaction (wheel), the D-pad's
  left and right by default, which do what Swap to previous and next
  interaction do outside it (step the interaction, or switch the lock).
  Next character (wheel), Y by default (callout "In power wheel: Next
  character"), leads through the next party member who can act, as
  Switch leader does outside it (`leader_view`; the same one it picks,
  skipping the dead and those another seat plays), and the wheel stays
  open, now on their powers, with the one they last used from it
  highlighted (the pointer on it, as a step puts it) or none where they
  used none yet, and the pad ticks as for a step (`Wheel::led`, `last`).
  The game takes the lead a few frames later; within a second
  (`wheel_view::LED_WAIT`) the change keeps the wheel open, and any other
  change of the body played (a click on a portrait, a death) closes it as
  before. It needs no change in the game's rules: it sends the lead Switch
  leader sends. Probes `next character keeps the wheel open on their
  powers`, `Y in the open wheel leads through the next character`.
  The pad's own Swap to previous and next interaction do nothing while
  the wheel is open, wherever they are bound; the keys' do. The five act
  only while the wheel is open. There a press of a button one of them is
  bound to (with its modifier held, for a chord) does nothing else until
  it is let go, so the D-pad's up and down choose no feat and change no
  saber style then. Outside the wheel they do nothing, and the D-pad does
  what it does anywhere. LB pressed in the open wheel blocks, as
  anywhere, unless one of them is bound to LB alone: then it acts there
  and does not block. The wheel's arrows
  show Previous and Next power's buttons beside them while a pad plays. The ring turns only while the
  highlighted entry has no arc of two or more items, because the same
  steps move through an arc. In a
  session that was started with one player seat, the host's clock runs at
  25% of normal speed while the wheel is open (`wheel_view::SLOW`). In a
  session started with two or more seats the clock never slows, even while
  a seat is still empty. The number of seats is set when the session
  starts. Entries the character cannot use now are grey and faded, as on
  the bar. Headless runs drive it with `ui powerwheel hold`, `up`,
  `point X Y` and `step N`, and `dump` writes a `wheel` fact. Headless runs
  hold a bar slot's key with `ui key hold slot N`, where N is the slot from
  1 to 10, and let it go with `ui key up slot N`. They hold [Aim] and
  [Attack] with `ui key hold aim` and `ui key hold attack`, and let them go
  with `ui key up aim` and `ui key up attack`. They hold the movement keys
  with `ui key hold forward`, `backward`, `left` and `right`, and let them
  go with `ui key up`. `ui key hold switch` exchanges the weapon sets. A
  headless run plays a pad through bevy's own gamepad input with `ui
  padbutton hold|up|tap BUTTON` (`RB`, `LB`, `A`, `RS`, or a settings name
  such as `DPadLeft`; a tap is let go the next frame) and `ui padstick
  left|right X Y`, so play reads its chords as a real pad's. `ui look 10 -5` turns the
  player's view 10° to the right and 5° up. `ui look to 90 0` turns it to a
  yaw of 90° and a level pitch. `ui look at g_sithtroop01` turns it so the
  crosshair's line meets the chest of the nearest living creature with that
  tag. A `dump` taken while the player has a gun out, seen from behind, writes a
  `play.sight` fact. It gives the angle between the barrel and the line
  from the muzzle to the point under the crosshair, the angles between the
  head's facing and the gun and the point, and the last shot's push.
- The action bar setup (`ui::screens::action_bar`,
  `game::bar_setup_view`). The Abilities page's "Action bar" button opens
  it, and so does `Action bar setup` in the key map, which has no default
  key or chord. The page shows the ten slots at the top, every power, feat
  attack and item kind the character can put on the bar as small icons in
  groups under them, and an info box on the right. The info box names the
  icon or slot under the pointer, or under the pad's focus, and shows the
  game's description of it. For an item kind, the info box has the kind's
  name as its title and says which item the slot uses. Force Pull, which has no row of its own in
  `spells.2da`, is named "Force Pull" and shows Force Push's icon, cost and
  description. The player drags an icon onto a slot to put it
  there. A slot dragged onto another slot moves there, or swaps with it
  when that slot is filled. A slot's icon dragged off the bar empties the
  slot. A right click on a power hides it from the wheel or shows it again.
  With the pointer over an icon, a slot's key puts the icon in that slot.
  On a pad, A on an icon and then A on a slot puts it there, X on a slot
  empties it, and Y hides or shows a power. While a pad plays the page
  shows the slots it reaches, as the HUD does, but slots 5 to 8 as large
  as slots 1 to 4 (`setup_sets`): two crosses side by side (the HUD's
  smaller second set, and its swap, are the HUD's alone). Each cross
  stands under a tag of the pad's own buttons for its chord, as the HUD's
  (`hud::HudBadges::SetTag`): "[LB]" and "[LB][RB]" as bound, with no
  words, centred over it (`group_heads`), and each slot shows its face
  button alone; a set the pad does not reach is left out with its tag.
  One switch, `action_bar::SETUP_GROUPS`, keeps the other look: `Plain`
  leaves the tags out and draws each slot's whole chord. The keyboard shows all ten. On this page grey means only
  that a power is hidden from the wheel. A party member another player
  controls gets no edits from this page. `ui down X Y`, `ui drag X Y` and
  `ui up X Y` drive a drag headless.
- KOTOR's status summary (`statussummary`, KOTOR 2's `statussummary_p`
  with the skin): what the scripts told the party (`docs/WORLD-STATE.md`'s
  table: journal entry added, XP and credits received or lost, light or
  dark side points, items received, named, and lost, KOTOR 2's influence
  and most Force points raised or lowered (`LBL_MAX_FP_GAINED`, `_LOST`:
  48610, 48611, each shown while what the statuses added to it is not 0);
  never what the party loots, trades or kills). As KOTOR's client, the statuses gather while a
  conversation, a fade or a screen is up, and the summary shows 0.25 s
  after its first status came and none is up, so that statuses raised a
  few frames apart show together: the layout's rows that apply, in its order, each as tall
  as its words (never less than its icon), the panel closing under the
  last. By default kjk shows it as notifications in the corner (below),
  because the mouse turns the camera in play and is not free to press an
  OK. With the Interface option "Notifications in the corner" off, it works
  as KOTOR 2's does. It stands in the middle of
  the window with an OK under the rows and stays until the player presses
  the OK, Enter, Escape, or a pad's A, B, X or Y. Statuses that come
  meanwhile gather into the next summary, shown 0.25 s after this one
  closes. In a window, while no other player has joined, the world waits
  under it, and a co-op session goes on. A headless run always shows the
  notifications in the corner, whatever the option says, because nobody is
  there to press the OK (`ui status journal`,
  `ui status xp N`, `ui status credits N`, `ui status light`, `ui status dark`,
  `ui status received ITEM` and `ui status lost` raise one from the console,
  and `ui datapad TEMPLATE` a datapad's pickup box).
  With "Notifications in the corner" on (the default), it has no OK,
  pauses nothing, stands just under the menu buttons in the top right
  corner, as wide as they are and lined up with their right edge (its
  words start just after their icons and wrap within it), slides in over 0.25 s, stays 6 s and fades over 0.6 s,
  a later one under it. Its words are in K1's own layout's blue, which the skin's
  recolouring would make yellow; K1's "Item(s) Received" has no place for
  the names, so they follow it as KOTOR 2's line has them
  (`game::progress`, `ui::screens::status_summary`).
  A status counts as new when it came later on the sim's clock than the
  last status the view gathered. A new world starts that count over, and
  every status in its first snapshot counts as new. Another module is a
  new world, and so is a save loaded from the menu. A save loaded in place
  is one too: the host's Load after the party fell, or a load during play.
  Its ticks go on from the world before, but its clock goes back to the
  save's, and the view tells the new world by that clock.

## The console

The console is disabled by default until you bind **Console** in Key
Mapping (Game category), which both sets its toggle key and enables the
console and solo cheats. Runs started with `--cmds` or `KJK_CONSOLE=1`
have the console enabled automatically (falling back to `` ` `` when
**Console** is unbound). The console cannot open while a movie is
playing.

The console drops down from the top of the window (40% of window height,
minimum 8 log lines) and draws over the HUD, menus, and dialogue without
pushing a screen onto the stack. It always uses KOTOR 2's UI colors and
button-rim art, with the Messages log font (errors in red) and Messages
scrollbar.

While open, the console captures all keyboard, mouse wheel, and mouse
button input so gameplay and underlying screens stay idle. It counts as an
open UI (`UiOpen`), freeing the cursor and marking the player busy in
co-op, without pausing the game.

- `Left`, `Right`, `Home`, `End` move the cursor; `Backspace` and `Delete`
  delete characters (max 256 characters per line).
- `Enter` runs the current input line. When no suggestions are open, `Up`
  and `Down` browse the last 200 commands (persisted in
  `console-history.txt` next to the settings file).
- `Ctrl+V` (`Cmd+V` on macOS) pastes text; multi-line pastes run each
  non-empty line in order (up to 64 lines). `Ctrl+C` copies the input line;
  `Ctrl+L` clears the output log.
- `Page Up`, `Page Down`, and the mouse wheel scroll the log.
- Typing updates up to 8 autocomplete suggestions below the console
  (hidden when the line is empty); item suggestions also display the
  in-game item name. `Tab`, `Shift+Tab`, `Up`, and `Down` highlight a
  suggestion, and `Enter` or clicking inserts it. Suggestions are never
  applied unless explicitly selected.
- `Tab` completes the word before the cursor, filling it immediately when
  only one match exists.
- `Escape` closes the suggestion list first, then closes the console.
- After typing a command name, remaining usage arguments appear dimmed
  after the line (e.g. `giveitem ` shows `TEMPLATE [COUNT]`).

Headless scripts drive the overlay with `ui console open`, `ui console
close`, `ui console type WORDS`, `ui console paste WORDS` (`\n` between
lines), and `ui console key NAME` (`tab`, `backtab`, `enter`, `backspace`,
`delete`, `left`, `right`, `home`, `end`, `up`, `down`, `pageup`,
`pagedown`, `escape`, `copy`, `clear`, `space`)
(`game::console_view`, `ui::screens::console`).

Saves created after using a cheat command outside test maps display
**Cheats used** on the Load Game, Save Game, Solo, and Host screens (in
KOTOR 2's unused time-played label). Bug reports include `console.txt`
with the cheats flag and console log.

**Characters, bookmarks, renames and select mode** on the Load Game,
Save Game, Solo, and Host screens (`ui::screens::save_groups`). The list
shows the saves of one character at a time, as KOTOR 2's does. Switch
Characters shows the next character's saves. The characters come in the
order of their latest saves. A screen opens on the saves of the
character being played. On the main menu it opens on the character of
the latest save. Each character made in character creation gets a number
of its own as its new game starts, and every save of that game records
it (`CharacterDesc::id`). Two characters with the same name therefore
keep their saves apart. A character made before kjk gave out these
numbers is told apart by everything else that was made in character
creation: the class, the sex, the portrait, the attributes, the skills,
the name and the feats (`saves::character_key`). Saves that recorded no
character at all are listed together as "Old Save Game". The character's
name shows above the save's picture.

kjk adds no buttons to KOTOR 2's layout for these, and the list keeps
its whole height. With the mouse and the keys, a right click on a save's
row marks the save as one to keep, and its row then shows a small
bookmark at its left end. The bookmark is in the interface's colour, as
KOTOR 2's row arrows are, and in the colour of the row's words while the
row is lit. The save's name stays centred in the row. A right click on
that save again takes the bookmark away. A save written over a
bookmarked save keeps the bookmark. A middle click on a save's row opens
KOTOR's save name box with the save's name in it, titled Rename, and its
OK gives the save the name typed. Bookmarking or renaming a save leaves
the list where it was. A Ctrl+click on a save's row turns on select mode
and picks that save (`UiInput::ctrl`, `Screen::other_click`). Ctrl+A
turns on select mode and picks every save in the list that is not
bookmarked (`Key::SelectAll`). In select mode, clicking a save picks it
or lets it go, and a picked save's row is red. Delete then asks once,
and deletes every picked save. In select mode the Back button reads
Cancel. Cancel and Escape leave select mode, and Back closes the screen
after that. While hosting, Delete is the seats button, so the Host
screen has no select mode.

With a pad (`ViewModel::pad_playing`), A loads the save the cursor is
on, as before. X bookmarks it, or takes its bookmark away, and X never
loads a save. Y turns on select mode, and in select mode A picks the
save the cursor is on, Y picks every save that is not bookmarked, and B
leaves select mode. The View button (Back, Select or Share on some pads,
the left middle button of a Steam Deck) renames the save. LB shows the
previous character's saves and RB the next character's, with a click.
While no pad plays, hints along the screen's foot show what the mouse
and the keys do, as the pad's hints show its buttons
(`Screen::mouse_hints`): a right click (Bookmark or Remove Bookmark), a
middle click (Rename), Ctrl and a left click (Select Saves) and Ctrl and
A (Select All), each only where it does something. Each input is an icon
drawn in the pad's buttons' look and at their size (`icons::INPUT_PREFIX`):
a mouse with the pressed button or its wheel lit, and a key's cap with
its name, CTRL or A, the two of a pair joined by a plus.
The hints' words, the pad's and these, are in the colour the screen's
layout writes its buttons' words in, passing over a button whose words
are lit in the highlight colour (`screen::hint_tint`). So the journal's
hints are in the interface's colour, as every other screen's are, and not
in the pale highlight (yellow in KOTOR 1) its first button is written in.
The pad's hints name each of these buttons by what it does. Y's hint
reads Select Saves, and Select All in select mode, so it never reads the
same as A's Select. The row the cursor is on has the focus's look while
the list has the focus, and its words pulse, so the focus shows as it
comes to the list, even with one save.

**The save's details** follow KOTOR 2's save screens
(`ui::screens::save_groups`). The area's name is split at its first " -
". The planet stands in the label over the bottom of the save's picture,
and the area stands under the picture (`save_groups::planet_and_area`).
Under the area stands the time played, "Time: 1H 43M"
(`saves::Meta::played`). The game counts it in real seconds while a
world is played, from a new game's start or on from the time played of
the save loaded. A save from before saves kept their time played shows
when it was saved there instead, and so does a save of a game loaded
from such a save. Each save's row shows when it was saved on a second
line under its name, "13:41:07 - 20, 08, 2024". That time is local on
Unix systems, and in UTC with "UTC" after it elsewhere. The inside of a
row's frame has room for one line only, so the two lines use the row's
whole height and run over the frame's top and bottom edges, as KOTOR 2
draws them (`paint::Look::over_frame`). The three boxes
under the picture show the portraits of the save's party members, the
leader's in `LBL_PM1` (`saves::Meta::party`). For a new save, the Save
screen's boxes show the party playing now. A box with no member stays
empty, with its frame drawn. A new save and an autosave are named after
the planet alone. The main menu's screen for a game alone is titled
Single Player.

**A save's screenshot** is taken as KOTOR 2 takes it
(`game::save_shot`). As a menu opens during play, over the world or
docked beside it, the window draws the world alone for that frame, with
no interface over it, and the frame is captured. The world stays drawn
under a menu that covers it for that frame (`ui_view::rest_scene`), and
the interface is left out (`photo_mode::bare_shot`). The picture is made
480 pixels wide and keeps the window's shape. A save made on the save
screens keeps it, written as `screen.png` in the save's folder, and the
Save screen's new save shows it (`ViewModel::shot_now`). A quick save
waits for a picture of its own, taken on the frame after its key, and is
made without one if none comes within 30 frames. An autosave keeps none.
A save with no screenshot shows its area's loading picture. The screens
draw a save's screenshot through the assets, by the name
`kjkshot/<id>/<saved>` (`SaveView::shot`), and let the screenshots go
once no save screen is open.

**The pad's keyboard** (`ui::keyboard`) stands under the save rename
box, the save name box, character creation's name box and the box that
renames a controller preset while a pad plays. Its keys are copies of the box's OK button, so they have the
skin's frames, corners, font and colours, and the stack's sounds. Four
rows of ten keys hold the digits, the letters and the marks ' , . and -.
The row under them holds Caps, Space, Delete and Done. Caps makes the
letters capitals, Delete takes away the last letter, and Done does what
the box's OK does. The pad's X takes away a letter and its Y types a
space, wherever the focus is. The rename box starts with its focus on
the first letter key, and a key typed goes after the save's name.
The save boxes are popups, so their keys stand under the box's root.
KOTOR 2's name layout in character creation reaches past the box that
it draws, so there the keys stand under the box's lowest buttons,
Cancel and OK, and each key is at most four fifths as tall as OK.

The bumpers switch the menu bar's tabs with the click that a press on a
tab makes (`screens::tabs::key`).

## The minimap and the map page

KOTOR's minimap at the HUD's top left (`ui::screens::hud::minimap`,
`game::map_view`): the area's picture (`lbl_map<area>`, the campaign's
own) at its own size, moved so the player's place is at `LBL_MAPVIEW`'s
centre and clipped to it, under the skin's border (`LBL_MAPBORDER`, shown
only with a minimap); the skin's arrow (`LBL_ARROW`'s texture, at its
size) at the centre, turned the way the player looks. An area without a
map in its ARE, or whose picture the install lacks, has none, nor does a
map TSL's `DisableMap` jammed: the page shows the skin's `lbl_static`
then, nothing on it [verify] (`WORLD-STATE.md`, "The area's map").

The map page (K1's `map`, the skin's `map_p`; `ui::screens::map`,
filled while a page is open, `game::map_view::page`): in `LBL_Map` the
part of the picture the map uses, as large as fits in proportion, centred
on black (K1's 440 by 256 fills K1's own label; the skin's 588 by 294 has
black either side). On it:

- the rest of the party (other seats' players, companions) as
  `lbl_mapcircle`, the base colour;
- each note shown (below) as `whitetarget`, 16 px, the base colour; the
  chosen one half again as large, the highlight colour. `LBL_MapNote`
  holds its words; `BTN_UP` and `BTN_DOWN` choose the one before and after,
  round, greyed with fewer than two, and a click on a note's mark chooses
  it (`Screen::click`, a click on no control). Return to the Ebon Hawk is
  labelled as `k_sup_guiopen` set it (`SetReturnStrref`, run on the host
  each time this player opens an in-game screen: `Action::ScreenOpened`),
  greyed with no label; while the return is refused (`Transit::refused`)
  it is greyed yet takes a press, which says why in a message box, as
  K1's map page does; else a press asks the label's question
  (`return_confirm`) and OK sends `Action::ReturnToShip`, the in-game
  screens closing; a click on the HUD's minimap opens the page
  (KOTOR's `BTN_MINIMAP`);
- the player's arrow where it stands (the skin's `mm_barrow_p`, else the
  campaign's `mm_barrow`; 32 px [verify]), turned as the minimap's.

Screens draw quads of their own over their layout (`Screen::quads`,
`Page::quads`): the page's picture and all that lies on it.

- **The map** (`asset_odyssey::map::AreaMap`, the ARE's `Map`): two world
  points and where they fall on the picture fix a scale for each axis;
  with north along world Y (`NorthAxis` 0, 1) world X runs across the
  picture, along X (2, 3) world Y does. KOTOR 1's pictures use the left
  440 of their 512 columns (its map page is 440 wide), KOTOR 2's all.
- **The arrow** turns clockwise by the north's yaw less the player's
  (`AreaMap::arrow`; norths +Y, −Y, +X, −X). A quad turns about its
  centre after its clip (`draw::Quad::spin`, on the GPU and in `raster`).
- **Notes** are waypoints' (`HasMapNote`, `MapNote`, `MapNoteEnabled`;
  `Instance::map_note`, `sim`'s `ObjectData::map_note`): shown as placed,
  or as a script's `SetMapPinEnabled` pinned them (`ObjectState::map_note`,
  `docs/WORLD-STATE.md`, "The area's map"), only where the party explored
  (K1's exe makes a note's button only on an explored point).
- **Fog of war**: what the party has not explored (the snapshot's grid for
  the area, `sim::fog`, the same for every seat) is dark over the
  picture's used part, on the minimap and the page alike, as K1's exe
  draws it (`CSWGuiMapHider`): over each unexplored cell the campaign's
  `blackdot` (a soft dark navy dot), four cells wide and centred on it; the
  dots overlap into dark and spill a cell or two over explored ground, so
  the edge fades rather than stepping. Nothing fades in time: a cell is
  explored or not (`ui::screens::map::fog`).
- The view is black under the picture, so beyond its edge nothing of the
  world shows (KOTOR's pictures are black round the plan; reone leaves it
  clear) [verify against the game].

```bash
kjk play --stage tar_m02aa --arrive wp_01_03 --headless \
  --moves '1s; 1s yaw 0; 1s yaw 90; 4s w yaw 270; 10s' \
  --cmds 'wait world; anim 1.8; wait 20f; screenshot; dump; quit'
# The page, the next note chosen, after walking some of the ring
kjk play --stage tar_m02aa --arrive wp_01_03 --headless --moves '1s; 4s w; 3s' \
  --cmds 'wait world; wait 6s; ui open map; ui press BTN_DOWN; wait 300ms; screenshot map; quit'
```

`dump` shows `minimap`: the picture, the player's place on it, the turn.

## The crosshair and hit marks

- **The reticle** (`ui::screens::hud::reticle`, `game::reticle_view`):
  with a blaster in hand the crosshair is its reticle, its shape by the
  gun (a cross for pistols and rifles, three prongs for repeaters, two
  brackets for bowcasters, long lines for disruptors, a broken ring for
  ion weapons, a ring of dashes for sonic weapons), thin white strokes on
  a dark edge. Its gap is the spread the next shot may stray by
  (`sim::combat::bloom::shot_cone`) as it lands on the screen through the
  camera's field of view (`hud::gap_px`), so it widens as the trigger
  stays held and closes after a rest: wider at once, narrower eased
  (`reticle_view::ease`). A gun holstered or lowered out of a fight
  (`reticle_view::drawn`), a melee weapon, and a disruptor's Sniper
  Shot while it is steadied show the dot alone, as the Reticle page
  says. The page's two blaster rows hide the reticle when off. It is drawn over the HUD as kept, in the HUD's frame as anchored,
  so a changing gap never redraws the HUD.
- **Hit marks** (`hud::hitmarker`, `game::hitmarker_view`): each blaster
  shot of the player's own that lands flashes four strokes on the
  diagonals outside the reticle, growing a little and fading: white for a
  hit, gold for a critical or an assured one, a kill four red ticks
  further out, a bolt a blade parried or deflected a short grey mark. A
  blade's, a power's or a grenade's hit marks nothing. Several in one step
  (a flechette's shards) are one mark, the strongest. Probes:
  `kjk gui probes` (`reticle_shapes`, `reticle_gap_matches_fov`,
  `hitmarker_fades`) and `kjk sim probes --only "reticle view,hitmarkers"`.

## Targeting and use

KOTOR's click on a door, container or creature, made for the JA camera:

- **The target** (`sim::target`, render side, `game::target_view`):
  what the crosshair (at the screen's middle: a dot, or with a blaster in
  hand its reticle, below) rests on within 10 m
  of the player and in sight, else the nearest within 4° of it and in
  sight, else the nearest within 2.5 m in front and in sight of the
  player's eyes (what lies at the character's feet). It holds 0.2 s.
  Pick volumes are cylinders (a creature 0.4 m by 1.9, a placeable 0.5 by
  1.5, a shut door 1 by 2.5; an open door none, its brushes only). A
  placeable hung over the floor the navigation mesh covers (a door's
  panel, invisible before its console: Yavin Station's, 1.1 to 1.7 m up)
  reaches down to that floor, one over no floor hangs about where it is
  placed, so the console drawn below its position is picked. A placeable
  with action points (the two use positions of its walkmesh) is also in
  sight when the line to its action point nearest the player is clear,
  ending as high above that point as a use looks
  (`interaction.using.action_sight_m`). Such a placeable is
  picked even where a solid stands between the camera and its body. Lonna
  Vash's body on Korriban lies inside a force cage, and its action point
  stands outside the cage. An action point behind a wall still hides the
  placeable. Targetable: doors but static ones, useable placeables,
  living creatures, and a downed party member (a seat's avatar, "Player
  N", or a companion, driven or not; lying, 0.8 m by 0.5). A living
  companion is a target whoever drives it, its AI or another player
  (owner, 2026-10-30: as KOTOR's party members are clicked and talked to),
  but only clear ahead of the player, more than its own radius in front
  (it follows at the heels and can stand close to the player: one there
  is not picked by a look past it); never the body the
  player itself plays; seats' avatars standing are not (no conversation).
  Its Dialog runs its dialogue hook as any creature's (K1's
  `k_hen_dialogue01` through `k_ai_master`, TSL's `k_hen_kreiadlg`, …),
  which begins its own conversation (`k_hcar_dialog`, `kreia`, …).
- **The block** (`ui::screens::hud`, K2's `mipc28x6_p`): fixed at the top
  centre, the target's name, a creature's vitality, up to three of what
  may be done to it with KOTOR's icons (`i_opendoor`, `i_openplace`,
  `i_useplace`, `i_dialog`, `isk_security`), the chosen lit and spelt out
  beneath (Open 365, Use 366, Dialog 371, Security 255). The mouse wheel
  chooses, and so do the keymapping menu's Swap to previous interaction
  and Swap to next interaction (by default the comma and the period, and
  on a pad the D-pad's left and right, by Previous and Next interaction
  (wheel) while the power wheel is open), on every object alike (a mine's
  Disarm and Recover too). Past the first or the last interaction, they step on to
  the next object along (a target with no interactions, such as an enemy,
  steps straight on), left to right as the view sees them, within
  reach (10 metres) and in sight, in any direction, a companion beside or
  behind the player too (`sim::target::stepping`): stepping on lands on its first interaction,
  stepping back on its last. The object stepped to stays the target until
  the view picks something else (`Targeted::stepped`). One the camera does not
  see turns the view onto it, to the middle of the screen, in a time as
  long as the turn is wide: a quarter of a second for a half turn, an
  eighth for a quarter turn (`target_view::LookTurn`). The turn speeds up
  evenly until halfway and slows down evenly after, so it starts and ends
  at rest and still takes the same time (`target_view::eased`). The view
  turns only while the player stands still. A step made while a movement
  key is held or the left stick is pushed does not turn it, even after the
  player stops. The view never turns onto an enemy, so a fight does not
  spin the camera. Moving, pushing the right stick, or turning the view
  with the mouse by more than 3 degrees in all during the turn stops it
  where it is, and the player has the camera again
  (`pick_view::TAKES_OVER_DEGREES`). The small movements of a hand resting
  on the mouse add up to less, so they do not stop it. The turn is aimed from where the
  camera will stand when it ends (it swings round the character's
  crosshair), so that one turn lands on the object, with no second turn
  to correct it. The camera goes straight to where it should be while the
  view turns and for 300 ms after (`play_view::View::snap_camera`), so it
  does not ease up or down after it. An object at the screen's edge (past
  80% of the way out) is turned onto too. With no target, a step takes the
  object nearest the way the view faces (`sim::target::nearest_step`). While a
  hostile creature is among the objects in reach, the player is in combat,
  and only enemies (hostile creatures and traps) can be stepped to
  (`target_view::steppable`). A hostile trap alone does not count as
  combat. Looking at an object still targets it in combat, as on `main`.
  With Interaction Stepping off (the Reticle Settings page), none of this
  happens: the keys and the wheel go round the target's own interactions
  only, as on `main`. While a pad plays and the target offers more
  than one action, those two actions' bound buttons are drawn beside the
  first and the last slot (`pad::cycle_badges`). A locked door or container: Open (its key, else its
  fail-to-open script and "Locked"), Security, Security with the best
  spike carried (owner, 2026-10-09: Open is the default; Security only
  for a body with ranks in it and not on a lock only its key opens, as
  K1). E on Open where Security is offered (the lock refuses it) moves the
  choice to Security, so the next E picks the lock: the games' lessons ask
  for a click on the Security icon, which play's crosshair has no cursor
  for (#231). While the classic combat mode is on, a locked door or
  container that may be bashed also offers Bash (string 368, the
  `i_attack` icon), last. A door or container may be bashed when it is
  locked, is not marked `Plot`, and has hit points left. Bash sends
  `Action::Bash`. The character walks to the lock as for Security, then
  attacks the lock with the weapon in hand once a round until the lock
  breaks. The action combat does not offer Bash, because there the player
  breaks a lock with the attack button; an open door: Use (its `OnClick`), and before it Close (1582, the
  open-door icon) where the player could open it again (not locked, not
  one only scripts open, not broken open, not leading out; nobody in its
  doorway, the host checks; its `OnClosed` runs). KOTOR offers nothing on
  an open door: Close is the owner's (QUIRKS.md Q-0330); a
  creature not hostile that speaks: Dialog; a hostile one shows its name
  and vitality, both red, and the items the player's body wears that it
  may use on a foe with a use left (a droid's stun ray or flamethrower:
  `Choice::Item`, the item's icon and name; E walks into the spell's
  reach and sends `Action::UseItem` with the foe); a downed party member:
  Revive (`isk_treatinj`, Treat Injury 257). `kjk play --class droid`
  plays the dev soldier as a droid.
- **The reticle** (`hud::interaction_reticle`, `target_view::reticle_on_screen`):
  a reticle is drawn round the target while there is one in sight, under
  the target block. It marks what the player may use or talk to: a door,
  a container, remains, a creature that is not hostile, or a downed party
  member, while the Reticle option "Interaction reticle on non-enemies"
  is on (`display.interact_reticle`, on at first). A hostile target has
  no reticle (owner, 2026-12-01), unless the Reticle option "Interaction
  reticle on enemies" is on (`display.enemy_reticle`, off at first). It is the campaign's own
  texture, in the interface colour. KOTOR 1 draws a ring
  (`friendlyreticle2`). KOTOR 2 draws four corner pieces that make a
  square with a gap in each side (`friendlyreticle`). With the option
  on, a hostile target takes the games' own combat reticle in both: four
  red arrows on the diagonals, pointing in (`combatreticle`; owner,
  2026-12-03). The reticle is drawn adding, as
  the textures' TXI asks. A creature's is centred on its head, as the
  original games place it: its model's head node as it is posed now
  (`head_g` on people such as Carth and Calo Nord, `head` on the Hutt, and
  the middle of the head model hung on the `headhook` of a body such as
  the Republic soldier's, Trask, the two-headed alien's top head
  (`headsml_g`, Ja'Gatcha, `target_view::MODEL_HEAD_NODES`), `target_view::HEAD_NODES`,
  `target_view::body_middle`). A creature whose model has no such node (a
  droid, a beast), and a door or placeable, is centred on the middle of
  its drawn model, the box around its meshes as they rest where the model
  stands (`target_view::object_middle`), so a footlocker's sits low on the
  box. A target whose
  model is not drawn, or has no meshes, is centred on the middle of its
  pick volume, half its height over its feet. The reticle is
  half as wide as the pick volume looks at that distance on the screen. An open door has no pick
  volume of its own, so it is measured as 0.8 metres wide, as a creature is
  (`target_view::RETICLE_LEAST_WIDTH`). Its side is kept between 20 and
  120 pixels of a 1080-high layout (`hud::INTERACTION_RETICLE`), so a far
  target's reticle can still be seen and a near one's does not cover the
  screen. It is placed again with each frame's camera, as the floating
  block is (`float_layers`), and it shows also while the block stands at
  the top centre. It is left out while the target's middle is behind the
  camera. Probes: `kjk gui probes` (`interaction_reticle_centred`,
  `interaction_reticle_kept`, `interaction_reticle_texture`).
- **The off-screen arrow** (`ui::screens::hud::offscreen_arrow`): while the
  target's middle is off the screen, a small chevron (">") near the left or
  right edge marks it. It shows on the side the target is on, and moves up
  or down with the way to it. It always points straight out from the
  exact middle of the screen through itself, toward the edge, as along a
  line drawn from the middle, so it never points sideways along the edge.
  It moves up or down at most 50% of the way from the
  middle to the top or bottom, clear of the minimap and the other HUD
  pieces in the corners (`hud::OFFSCREEN_ARROW_RISE`). Its tip stays
  40 pixels of a 1080-high layout in from the edge, so it never touches
  it. Every piece of the HUD counts as part of the edge as well: the arrow
  never covers one, and keeps 8 pixels from it, moving in from the side or
  toward the middle past it, whichever is the shorter move
  (`hud::arrow_clear_of`). A target behind the camera shows the arrow on
  the side it is on. One
  straight behind keeps the side the arrow was on. The arrow appears once
  the target is 2 degrees past an edge of the screen, and goes away once
  it is back on the screen (`target_view::ARROW_BUFFER_DEGREES`), so a
  camera moved back and forth across the edge does not make it flicker.
  It is kjk's own smooth chevron texture (`ui::icons::chevron_icon`),
  drawn from a 128-pixel square so that its edges stay clean, in a square
  36 pixels of a 1080-high layout wide (`hud::OFFSCREEN_ARROW_SIDE`). It is
  tinted with the interaction reticle's brightest and most opaque colour
  (`hud::reticle_ink`): blue for a target that is not hostile, and the
  combat reticle's red for an enemy, adding as the reticle does. It shows only while both the target's reticle row
  and its arrow row on the Reticle Settings page are on. Probes: `kjk gui
  probes` (`offscreen_arrow_sides`, `offscreen_arrow_moves`,
  `offscreen_arrow_drawn`, `offscreen_arrow_ink`) and `kjk sim probes
  --only "interaction stepping"` (`step_turn_eased`, `step_turn_on_time`,
  `step_combat_enemies_only`, `step_order_round`).
- **E** does the chosen: at once within four fifths of its reach (doors
  2 m, Dialog 4 m, else 2.5 m; the host checks the whole reach), else the
  player walks there first. A door with action points (the two use
  positions of its closed walkmesh, `<model>0.dwk`: one before it, one
  behind) is done from the one on the player's side, a walkable one first,
  within four fifths of 0.75 m past a humanoid's personal space
  (`sim::target::Spot`; K1's and TSL's `CSWSCreature::GetUseRange`), so
  the player never walks into a wide door's face, and the host also takes
  a door's use from there. The walk (`sim::target::Walk`): a walker, or
  straight at it where no route leads, as before a door that leads out;
  steered in place of the keys, keeping its hand and power;
  its own move, jump or attack ends the walk, as do a screen, a
  conversation, the target going or no longer offering the choice (a door
  opened, a creature turned hostile). A walk that comes no nearer for a
  walker's stall while within the whole reach does the choice there: a
  shopkeeper behind a counter no way leads round (Greeta Holda in
  Anchorhead's Czerka office, talked to from 3.4 m; issue 204). 10 s of
  the sim's time or three stalls short of the reach: "out of reach". The `USE` bit is scripted `--moves … use`'s.
- **Revive** (`sim::target::Reviving`): there (within 2 m, else after the
  walk) the player asks for that body (`Action::Revive`, wire 23), turns
  to it and holds use (`USE_HELD`) with no key down until it stands
  (`docs/FALLING.md`). Its own move, jump or any
  action ends the hold (E again changes nothing, as during a walk), as do
  the body standing or going, and the host's revive breaking off (a hit,
  the body no longer ahead) or not beginning within 1 s (another player
  revives it). The block keeps the body's name and Revive lit (busy, as
  during a walk); its bar is the revive's progress, "Reviving" beneath.
  The downed player's own block names its reviver over the same bar.
- **The host** (`sim::world::uses`): a seat's `Action::Use { object,
  verb }` (wire 16) is checked (a verb the object takes, within reach, in
  sight) and does what the use key does; the games' scripts see their
  usual events (`OnOpen`, `OnUsed`, `ScriptDialogue`, `OnClick`, …).

  The target glow (`target_glow`) takes the reticle's place for a target
  that is not hostile while the Reticle option "Vanilla Reticle
  Appearance With Non-enemies" is off, and for a hostile one while "Enemy
  reticle style" is Glow. It is a thin glow round the outline of the
  target's drawn model, in the HUD's own colours: the interface colour
  (`ui::skin::interface_colour`, KOTOR 1's blue and KOTOR 2's green) round
  a door, container, corpse or character that is not hostile, and the red
  of a hostile target's name and bar (`ui::screens::hud::HOSTILE`) round a
  hostile one. It looks like light coming off the target, but it lights
  nothing. It is strongest at the outline and fades to nothing about 4
  pixels out at a 1080-high window, and it is never opaque (at most 75%).
  A new target's glow fades in over a quarter of a second. The glow of the
  target the player looked at before fades out over a quarter of a second
  at the same time.

  Each of the target's meshes gets a copy of itself on a layer of its own
  (`target_glow::MASK_LAYER`), and so does every other solid mesh of the
  scene, as an occluder. A camera of the glow's own follows the scene's
  camera and draws those copies into a mask of floats at the window's
  size, with four samples a pixel: the fading-in target in one channel,
  the fading-out target in another, the target's distance from the camera
  in a third, and the nearest occluder's distance in the fourth. The
  target is hidden wherever an occluder stands in front of it. The pass
  that puts the screens over the world (`ui_composite.wgsl`) spreads the
  mask out on three rings round each pixel and shines the glow's colour on
  the world outside the outline, under the screens, as the low health
  vignette is drawn. A ring's tap counts only while the surface at the
  pixel is no nearer than the outline it reads, so the glow never shows in
  front of a wall or of someone standing before the target, the player's
  own head included. A mesh that only adds light (a glow, a flame, a
  blade) is not part of the outline.

Approved tests: `use_actions`, `use_scripts`, `use_walk`; the block's
checks are in `gui_layouts`.

### Area transitions

KOTOR names the area a door or exit leads to while the player faces it:

- **Which** (`sim::transition::faced`, render side, `game::target_view`):
  each door and trigger that leads to a module (`ObjectData::exit`) is
  met by the line the player faces, across the floor, within its reach
  (`targeting.transition.reach`): a door by its pick volume, standing
  ahead; a trigger by its outline, where the line first crosses it. It
  must be in sight of the player's eyes; the nearest wins, asked again
  every frame (nothing holds). Only while the HUD is up and no screen. A
  static door is not named while it is closed. Both games' programs treat
  a static door as scenery, which the player can neither target nor use.
  A script can still open one, and once it is open, the banner names it
  and walking into its doorway leads out (`ObjectData::is_static_door`).
- **What**: its `TransitionDestin`, cut as KOTOR's client cuts it: the
  part after the first dash and the character after it ("Taris - Upper
  City South" shows "Upper City South"); none without a name.
- **How** (`ui::screens::transition`): KOTOR's panel (K1 `areatransition`,
  TSL `areatrans_p`, the skin's): the strip, the name on it in the
  campaign layout's colour (K1's blue), the running-man icon beneath,
  centred under the target block and its words (KOTOR's stands at the
  same place across the top). The dumps carry it (`transition`).

## Barks

A one-liner or a script's `BarkString` or queued `ActionBarkString`
(`DIALOGUE.md`; neither barks while a conversation holds the world, as
both games' executables drop them), from the snapshot's barks
(`game::bark_view`, `ui::screens::bark`):

- **The bubble** is KOTOR's `barkbubble` (K2's `barkbubble_p`, skinned),
  over the HUD and under the screens, the latest bark alone, for as long as
  the sim keeps it; gone in a conversation, shown in a minigame. The panel
  grows to the words: the label as tall as its lines, the label's left
  again above and below (reone's reading). Drawn at 0.7 of a layout
  stretched to the window's height (`bark::SCALE`, the owner's call when
  the HUD was drawn so: at its size the bubble was too big), its
  words in the colour the campaign's own layout gives them (K1's blue),
  not the skin's (KOTOR 2's pale colour would be K1's yellow).
- **Where**: over the speaker while it is drawn and in front of the
  camera, the panel's bottom centre 0.3 m over its head's node (2 m over
  where it stands without one), kept inside the window; else where the
  layout puts it, as far from the middle as there (the Ebon Hawk's
  turret: `BarkString(OBJECT_INVALID, …)`; a minigame hides everyone).
  The real game's placement over a speaker is [verify]: reone draws the
  bubble at its layout's place only.
- **Its voice** (`SOUND.md`, "What plays when").

```bash
kjk play --stage m12ab --global K_KOTOR_MASTER=10 --global K_TURRET_SKYBOX=10 \
  --headless --moves 30s --cmds 'wait 1s; clip bark 6 12; quit'
kjk play --stage tar_m02aa --arrive wp_01_03 --aim Ithorian --talk Ithorian \
  --headless --moves 20s --cmds 'wait 300ms; screenshot; quit'
```

`dump` shows `bark`: its words, the point over its speaker, its voice.

Saving and loading: saves live in
`saves/` beside the settings (`KJK_SAVES` names another folder); F5 quick
saves, F9 quick loads (both rebindable); a save is refused in a
conversation, in combat (`Snapshot::in_combat`), during a break or a ready
check, while an area loads, during a movie and while down, saying why
(`saves::refusal`); another player's conversation or pazaak match is told
by its body's name ("Carth is in a conversation.", "Carth is playing
pazaak."; a conversation the first guest's body in seat order stands in),
the saver's own, a party conversation, the host's and two others' in
KOTOR's words. A
load opens no container's screen: a container a seat held open when the
save was made (a guest's, a quick save while looting) loads closed and
held by no one (`sim::containers::let_go`), as KOTOR's loot screen opens
only by looting. `kjk --load <id>` opens on a save; the console's `ui
save [name]`, `ui quicksave` and `ui load <id>` do what the screens do.
A save hosted holds the seats chosen (its guests take its companions;
`kjk host --load <id>`). A guest keeps a copy of every save its host
makes, listed as
"<name> (from <host>)"; another build's copy is refused, with why.

The fall (`docs/FALLING.md`): a revive shows in the target
block (`TargetView::progress`, above); the whole party down holds the
lost box (`lost`, on `confirm`) open on every seat, from the snapshot's
`lost` (`ui_view::fall`): the host's Load raises `Intent::ReloadLatest`
(the host's own latest save, never a copy, loaded in place for everyone;
`ui reload`; one that does not read is told over the box), a guest's box
has no button.

Waiting: screenshots in the save list.
