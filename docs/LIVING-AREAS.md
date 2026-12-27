# Living areas

A mod can fill an area with people who have something to do. They sit, lean,
work, talk and walk from one place to the next. They also react when the
player bumps into them, draws a weapon or hurts somebody. The crate is
`crates/living`. The first area is the Refugee Landing Pad on Nar Shaddaa
(301NAR). The second one is the yard of the Refugee Quad (302NAR). No engine
code names an area. `tools/living` makes the data of both.

An area without the files below runs exactly as it did before. No people are
added, and nothing is written to its saves.

## What an area shares with the others

| File in `tools/living` | What it is |
|---|---|
| `library.toml` | Everything that no area owns: the furniture with its seats, the things people take into their hands, the sounds, the activities, the roles and the small scenes. |
| `bodies.toml` | The people: their look, clothes and voice. |
| `areas/<module>.toml` | One area: where its things stand, who lives there, and which scenes play there. |

A piece of furniture brings its places with it. A card table has four seats, and
a bench has two. Put `life_cardtable` into an area, and four people play cards
there. A table in an area file replaces the table of the same name in the
library. A scene in an area file can take the library's scene with `like` and
say with `spots` where its people go.

## A new living area

1. Run `kjk export-room MODULE --out ROOMS` and `kjk modules tsl MODULE >
   MODULE.txt`.
2. Run `tools/living/floor_plan.py ROOMS MODULE.txt FLOOR --draw plan.png`. The
   picture shows the walkable ground, the walls and the area's own characters.
   `--hints` measures places against walls and rails, and `--rooms` prints the
   room tables of the area file.
3. Add the people to `bodies.toml` and write `areas/<module>.toml`.
   `areas/302nar.toml` is a short example. An area with people needs
   `refuges`. These are the points that people run to when they are afraid, such
   as a passage or the ground behind a wall. Name at least four, on different
   sides of the area, and spread them. People choose the ones that the danger
   does not see, and three people at one point look like a crowd. kjk also uses
   them to find out which ground belongs to the ways of the area.
4. Run `tools/living/make_mod.py OUT --clips FOLDER`. It prints a line for a
   place that nobody can reach, because something solid closes the ground there.
5. Run `tools/living/ways.py ROOMS MODULE.txt FLOOR OUT`. It walks the ground
   with and without the new things. It lists what is cut off, which ways became
   narrow, and at which places a person shuts a way. Nothing may be cut off.
6. If it rains in the area, run `tools/living/floor_plan.py ROOMS MODULE.txt
   FLOOR --roofs OUT`. It lists the places without a roof. Nobody plays cards or
   sleeps in the rain, so put `life_canopy` or `life_tarp` over such a place, or
   move it.
7. Play the area without pictures and check it with `tools/living/watch.py`
   (see "Looking at it").
8. If the area is drawn under a light bake, bake the light of the new things
   too. Without it they are lit as characters are, so a thing in a bright spot
   can look too dark. First run `make_mod.py OUT --clips FOLDER --light new`,
   which names a light picture for every thing. Then run `kjk detail-bake` with
   this mod and with the settings of the area's own bake. Last, run
   `make_mod.py OUT --clips FOLDER --light BAKE/MODULE/b`. It copies the pictures
   of the things into the mod's `rooms/light`. The rooms keep their own bake. Do
   this again when a thing moves or when its model changes.

## Files in the mod

| File | What it is |
|---|---|
| `living/<module>.toml` | The places, people, small scenes, voices and noises of the area. `crates/living/src/area.rs` explains every key. kjk refuses a file with a name that means nothing, and the log says which name it is. |
| `living/clips.bin` | The animations. `pack-clips` writes this file from the clips of `tools/life_clips`. |
| `override/<template>.utc` | One creature template for each new person. The name of the template begins with `kjkl_`. |
| `areas/<module>.toml` | The new objects of the area. A box with `role = "solid"` stops people. A box with `role = "block"` stops nobody, but nobody plans a way through it. |

## Places

A place is for one person. A bench for two people is two places. `at` is where
the feet are, and `yaw` is the way the person faces. When objects stand close
around a place, `steps` names the points that the person steps along, from the
free ground inward. The person takes the same steps back when they leave. `out`
lists more ways to leave, each from the free ground inward. The person then leaves
on the way that is nearest to where they go, and somebody who is afraid leaves on
the way that is farthest from the danger.

A person who sits, leans or kneels stays exactly at the place, also when the
furniture is nearer than their collision box is wide. Nobody else takes the place
while somebody stands there.

Put a `closed` box around a table with seats, as `life_cardtable` in
`library.toml` has. Without it, people plan ways between the table and its seats
and stop there.

A `[[closed]]` table in the area file closes a piece of ground that has no
furniture, such as a dead corner. People who pass keep out of closed ground. A
person whose place is inside it leaves the way at the nearest point and walks
straight to the place. The place needs no `steps` for that.

Some of the game's rooms have a floor that goes on behind a rail or a post, and
people would walk through it. Close that floor too. `tools/living/through.py`
finds the people who did this in a run (see "Looking at it").

People walk round each other. A person looks at everybody who stands on the way
to the place, and at everybody who is going to cross it in the next 2.5 seconds.
The person passes at the side where there is room, and comes back to the way
behind the last one. Nobody walks more than 6 metres farther because of others.
When there is no room near the place, the person takes another one beside it, such
as the next side of a fire. Otherwise the person waits for at most 2.5 seconds and
then chooses another place. A person with a box in the hands waits for 9 seconds, and then
puts the box down. Somebody whose work it is lifts that box again later.

People walk straight to the farthest corner of their way that they see. The game
looks for a way from both ends, and they take the shorter one.

People follow a wall when a step would end inside it. They turn the step by at
most 82 degrees and make it shorter. People who touch somebody slide past them in
the same way. The game's own characters keep the older rules, because the
recordings depend on them.

These people open an unlocked door that their way leads through. A door is a wall
to them when it is locked, or when it has a script that runs as it opens, because
no script may hear of these people. Put a place on the same side of such a door as
the person's other places.

An area can have at most 36 residents, and at most 20 boxes and tools. kjk refuses
a file with more, because each player of a co-op game receives what they all have
in their hands. The game's own characters do not count.

People at one thing belong together, and so do people at things that share a
`group`. They talk in turn and look at each other. Give the seats beside a fire the
fire's group with `places = { group = "fire" }` in the thing's table.

Leave at least 1.3 metres between a solid thing and a wall, or put the thing
against the wall. People try to walk through a narrower gap and can get stuck in
it.

Some animations need a certain distance to the wall behind the person. For `lean`
the wall must be 0.42 metres behind the feet. For `sit_ground` it must be 0.75
metres behind them, because the hips are far behind the feet. With less distance
the back is inside the wall.

When several places stand under one roof with posts, turn them so that people come
to each place through another gap between the posts. A person who stands in the
only gap keeps the others out. When a place is on the side of a wall, and the
others at the same thing would shut the way out, leave it out with
`without = ["s"]` in the thing's table.

## Activities and scenes

An activity names the animations that people play at a place, and how long they
stay. These keys need an explanation:

- `tool` is a thing that stands at the place, such as a broom in its bucket. The
  person takes it when the animation reaches its `grip` or `take` event. The
  person puts it back at the `lets_go` or `put` event. When somebody runs away
  with the tool in the hand, it falls to the ground. It stands in its place
  again after every player is more than 18 metres away from both spots. With
  `stays = true`, the thing stays in its place when the person lets go of it. The
  bowl and the cup on a counter do that.
- `served` is for a guest who needs somebody else first. The guest asks with the
  animation `asks`. The person who does `by` at the same furniture answers with
  the animation `with`, and the guest begins. Nobody goes to such a place while
  the other person is away. At the food stall, the guest asks, the cook fills the
  bowl, and the guest eats. A bartender can use the same key. `anew` is the
  animation with which the other person puts a new thing on the counter after
  somebody dropped the old one. That animation has a `take` and a `put` event.
- `takes` is for somebody who takes a thing away and uses it at another place.
  `to` is the list of activities there. Each of them has `brought` with the name
  of the thing, and nobody else goes to it. `back` is the animation with which the
  person puts the thing back where it came from. At the food stall, a dock worker
  takes a bowl, leans against the end of the counter or sits down on a bench
  within 16 metres, eats, and brings the bowl back.
- `walk` and `turn` on a `held` thing name the animations with which people walk
  and turn on the spot while they carry it.
- `eases = true` is for rest that a hurt person may take. Somebody who was struck
  down walks slowly to such a place, with a hand on the ribs, and does nothing
  else for some minutes.
- `faces = true` is for a place where people talk while they stand. The person
  turns to the one it talks with before it speaks or listens. Nobody goes to such
  a place to stand there alone. A person goes there when somebody is there
  already, or takes a neighbour along. A person whose company has left goes away
  as well after 6 to 15 seconds.
- `jumps` is the animation with which a person who sits or leans is on their feet
  in a fright. It ends in the first pose of `guard_loop`. `rises` is the animation
  with which somebody proud or rough gets up from the same seat. It ends in the
  first pose of `braced_loop`.
- `greets` is the animation that a person plays when somebody comes to a place of
  the same furniture. The cook greets a guest with it.
- `clips` can name more than one animation. The first one is a loop, and the
  others are played once now and then between two rounds of it. A person leans, for
  example, and rubs the neck after the first or the second round. Without the
  others, somebody who looks for long sees the same movement again after the same
  time.
- `lies` on a `held` thing is how high its middle is when it lies on the ground.
- `falls` on a `held` thing has two numbers. The first is how high (metres) it is
  when the hands let go of it, and the second is how far (degrees) it has turned
  when it lies on the ground. A bowl of food has `falls = [1.05, 180]`. It falls
  when somebody runs into the person who has it. A thing without `falls` topples
  over, as a broom does.
- `haul` is for people who carry boxes. The person lifts the box at a place,
  carries it to an empty place with the tag in `to`, and puts it down there.
  `thing` is the `held` thing that the haul is for. It is `crate` when nothing is
  said. Nobody goes to a place without a box for its haul, and nobody lifts one
  while every place for it is full. `stays` is how many seconds a box lies there
  before somebody carries it on.
- `stock` on a place is the box that lies there from the start.
- `makes` on a place is what a box there turns into after 25 seconds, while no
  player sees it. The cook has then unpacked a full box, or somebody has filled an
  empty one. With it, full boxes always go one way and empty boxes the other way,
  and nobody carries the same box back.
- `like` on a `held` thing says that it looks different from another thing and is
  carried the same way. An empty box has `like = "crate"`, so the animations for
  the full box also work for it.

`ignores` at the top of the library is a list of the game's own animations, by
their numbers in the scripts. The game's characters make these gestures at random,
also when nobody is near them. While the option is on, a character only makes them
in a conversation or a cutscene.

A scene is a short event between two or three people. With `loud = true`, the
people nearby turn their heads to it now and then. A second loud scene waits
until 150 seconds after the first one began, and any scene waits until 17
seconds after the one before it. Two people never stand together where they
would shut a passage. A beat with `leaves = true` ends the scene for one person,
who then goes on with the day while the others finish. A beat with `takes = "b"`
has a person sit down where person `b` sat.

## Noises

The key `noises` of a thing in `library.toml` lists the sounds that the thing makes
now and then, or all the time. A `[[noise]]` table in an area file is a sound of a
spot in the area.

- `every` is how many seconds pass before it is heard again, at least and at most.
- `heard` has two distances in metres. Up to the first one the noise is heard at
  its full loudness. At the second one it is silent. Every noise needs this key.
- `loud` is how loud it is at its full loudness, from 0 to 1. It is 1 when nothing is
  said.

Keep noises quiet. Sparks have `loud = 0.2` and are heard within 7 metres, and
between two of them 25 to 70 seconds pass.

## Roles

A role says how a kind of person spends the day, so that people do what makes
sense for them. The cook cooks, dock workers carry boxes, and refugees sit by
their things. `library.toml` has the roles, and every area uses the same ones.

```toml
[role.mechanic]
works = { kneel = 2, panel = 2, console = 1 }   # activities, and how often each is chosen
shifts = [2, 4]                                 # works at 2 to 4 places, then rests once
rests = { eat = 1, sit = 1, lean = 1 }
roams = 14                                      # never farther than 14 m from home
```

`breaks` says how long a rest lasts, when that is not what the activity says. A
person never does an activity that the role does not name. A person without a
role uses every place that lets its kind in.

Keep an area believable with these rules:

- Give everybody a reason to be there. A person without work, a home or
  something to wait for does not belong in the area.
- Every object has an owner or a use. A tool stands where somebody works with it.
- Most people stay where they are. In 301NAR, about 1 of 10 people walks at any
  moment.
- Few loud scenes. They are noticed because they are rare.

## People

Each person has a temper: `timid`, `calm`, `proud` or `rough`. The temper
decides what the person does after the third bump, and how fast fear grows and
fades. To be run into twice in a row is as bad as three light bumps. A player who
only walks past somebody has not bumped into them, and somebody who sits or leans
notices only a player who runs into them.

After the third bump a timid person walks away and a calm person waves the player
off. A proud person argues. A rough person shoves the player, but only when the
player is within 1.15 metres and in front of them. Otherwise the rough person waves
the player off too. The shove is heard only when the hands reach the player. When the
player goes on, a proud or rough person steps up to the player with a finger in
their face. That person stays turned to the player for up to 8 seconds while the
player stands within 1.8 metres. The friends of a rough person look at the player
from the second bump on, when they stand within 4 metres.

The simulation decides everything that people do, so every player in a co-op
game sees the same. The picture adds only small movements, such as a glance.
The area's scripts never find these people. `GetFirstObjectInArea`,
`GetNearestCreature` and the functions like them skip a creature whose template
begins with `kjkl_`.

The game's own characters stay near their spot. They stop at once when a script,
a conversation or a cutscene needs them. A `[[native]]` table names each of them
by `tag`, with what the character `does`. Its `temper` says how the character takes a
fright, as it does for a resident. The default is `calm`. A thug is `rough`, and
stares at the danger where a calm person cowers.

Some of the game's scripts have a character walk from one random spot to the next
without an end. Give such a character `strolls = true`. The character then stops
for 14 to 45 seconds where it is in nobody's way and sees people within 9 metres.
It looks at them, does one of the things in `does`, and strolls on for 12 to 40
seconds. It turns on the spot before it walks, and it never faces a wall while it
stands. Do not use the key for a character whose walk leads somewhere, because it
would come late.

A gesture against the rain, such as wiping the face, belongs only to places
without a roof. `idle_wet` has it, and `idle` does not.

The player's companions rest when the player has stood still for 5 to 14 seconds.
A companion sits down on a free seat within 4.2 m of the player, joins people who
already talk or play cards there, or stays on the spot. `companions` in the area
file names what a companion does on the spot. Companions get up and follow again as
soon as the player walks, draws a weapon or fights.

A weapon alarms people for 12 seconds after somebody takes it out, and for 25
seconds after somebody has used it. After that, people go on with their day although
the player still has it in the hand. They look at it now and then. The player alarms
them again by holding the weapon at one of them for 1.6 seconds from within 3
metres.

A person who sees such an alarming weapon within 9.5 metres does not rest. The
person stands ready with the hands before the chest, cannot move, or stands with
folded arms and watches, as the temper decides. Somebody beside the weapon does
this after 0.2 to 1.3 seconds, and somebody 10 metres away after 0.9 to 2 seconds. This tense pose (`guard`, `frozen`
or `braced`) lasts as long as the weapon alarms people and is within 12 metres. After a
moment, the person walks backward, away from the weapon and with the eyes on it. Timid
and calm people then leave. Proud and rough people stay and watch. When the weapon
is nearer than 2.8 metres and there is no room behind them, everybody steps
aside.

A blow and a shot are heard within 22 metres. Everybody in that distance turns
the head to it within a second, unless it is behind them. Those who are near
enough to be afraid also stop what they do. They do this again at the next blow,
even if they had calmed down since the first one.

A person who is afraid steps back first and keeps the eyes on the danger. Then the
person walks or runs to a refuge, on a way that does not lead past the danger.
The fear fades. The person comes back after it is gone and nobody dangerous is
near the place any more. A person always chooses the next place before leaving the
last one, so nobody walks around without a goal. The next place is never at the
same table or the same fire. A person who has nowhere else to go stays longer.

A player can strike every resident. A resident whom a blow, a shot or a Force power
hits falls down. A second hit with a weapon or a Force power kills somebody who lies
on the ground. Bare hands do not kill, and the person only lies there for longer. In
a fight with somebody else, a blow that goes astray harms nobody. The game's own
characters cannot be killed in this way, because the story needs them. They take a
fright instead.

Somebody who was struck down stays on the ground for 25 to 40 seconds, and
longer while the culprit stands beside them. People who come by stop and look.
Whoever is near and no longer in a panic kneels down beside the one who lies there
and helps them up. Friends who ran away come back to help when they have calmed
down, even if they cannot see the wounded person from where they are. The hurt person
then limps to a place where they can rest, and is 35% slower for 7 to 12 minutes.
Somebody whom a fright drove away from work, such as a cook, stays where they can
see the place for up to 100 seconds, and goes back to it as soon as the danger is
gone.

The `[law]` table names who hears of a crime. `told` are the tags of the game's
own characters that a witness runs to, and `sends` is the role of the people who
then look for the player. In an area without this table, nobody tells anybody of a
crime and nobody looks for the player.

When the fright is over, people go on with their day. For 8 minutes after a crime they
remember who did it, and they remember the worst thing that this player did. They show it
in two ways only. When the player is within 4.2 metres, a person looks at them now and
then. When the player is within 3.2 metres, a person can say a remark. After a remark
nobody says another one for 35 to 80 seconds, and the same person says none for 4
minutes. Nobody stops what they do for this.

`remarks.toml` in `tools/living` has the remarks. `on` says what a remark is about:

| `on` | When it is said |
|---|---|
| `armed` | The player has a weapon in the hand. |
| `bumped` | The player has bumped into this person too often. |
| `menaced` | The player held a weapon at somebody. |
| `struck` | The player struck somebody down. |
| `fought` | The player fought the area's law. |
| `killed` | The player killed somebody. |

`tempers` names the tempers that a remark is for. A human says a recorded line of the
game, so `voice` names the recording and `says` is its text. Everybody else speaks in
the sounds of their own language, with the text as a subtitle.

A file in `tools/living/talks` has the conversation with those people. `moves` on a
line is the gesture of the speaker: `talks`, `insists`, `nods` or `points`.

## Animations

`tools/life_clips` makes the animations in Blender. Each one has a motion sheet
in `tools/life_clips/sheets` with its poses, times, contact points and
references. The clips store where the hands, feet and hips go. kjk works out
the joint angles for each body when it loads the area, so the same clip fits a
human, a Rodian and a Trandoshan.

`life-clips check` measures every clip on the bodies of the area. A foot, hand
or hip that touches something may slide at most 2 cm, and it must be within 3 cm
of the surface.

One animation goes over into the next in 0.1 to 0.5 seconds. `BLEND` in a clip
module is the time for all its clips, and `BLENDS` names clips that need another
one.

### Other skeletons

The clips are not made for one skeleton. `crates/life_clips/src/joints.rs` finds
the joints by their names. It knows KOTOR's names, the names of Unreal Engine's
mannequin and Mixamo's names. A body that kjk loads needs nothing else. The
modern hero bodies keep KOTOR's names, so they use the first list.

Every clip was measured on the modern man and woman with the pose correction of
`crates/body_motion`. When a branch brings that correction together with living
areas, it needs these three changes:

- A life clip is made for the body that plays it. So `own` is 1 for these clips
  in the correction. With a lower number the correction moves hands and feet
  away from what they touch.
- The clips in which somebody sits, kneels or lies belong in the correction's
  list of clips that do not stand. Otherwise it plants the feet as if the person
  stood.
- A tool that draws a modern body outside the game takes the bind pose from the
  skin itself. The arms of the skeleton's rest pose hang lower than the arms of
  the skin.

`life-clips` also writes the clips into a model file for other programs:

```bash
life-clips check tsl clips/ figure.glb                      # measures every clip on that body, a .glb or a .mdl
life-clips export figure.glb clips/ figure-with-clips.glb   # writes the model with all clips as animations
```

Each animation in the new file says whether it loops, how it blends, how high its
seat is and when its events happen. `tools/life_clips/figure.py` makes a plain
test figure with Unreal's bone names, and `tools/life_clips/exported.py` films
the result in Blender.

## Looking at it

```bash
kjk playthrough tsl 301nar "wait 900s" --goal-seconds 9000 --profile my.toml   # plays the area without pictures, faster than real time
KJK_LIFE_LOG=1 kjk play …     # the log says what each person begins to do, and where everybody is twice a second
```

`tools/living/watch.py` reads the trace of such a run. It lists what each person
did and every fault: a person in something solid, two people in one another,
somebody beside their seat, feet that slide, somebody who swings round without a
step, somebody who walks backwards, and somebody who walks off and comes back for
no reason. It ends with an error when there are faults. With `--diary` it prints the day of
each person: where they were, what they did there and for how long. Read it to
see whether each day makes sense.

```bash
export KJK_MOTION_TRACE=$(python3 tools/living/watch.py MOD 301nar --who)
kjk playthrough tsl 301nar "wait 900s" --goal-seconds 9000 --profile my.toml
python3 tools/living/watch.py MOD 301nar kjk-artifacts/runs/<run>/motion.txt
python3 tools/living/through.py ROOMS 301nar.txt 9.667 kjk-artifacts/runs/<run>/motion.txt
python3 tools/living/long_ways.py ROOMS 301nar.txt 9.667 MOD kjk-artifacts/runs/<run>/motion.txt
```

`tools/living/through.py` reads the same trace. It lists everybody who walked
through a rail, a post or another thing that the game's own rooms draw.
`tools/living/long_ways.py` lists everybody who walked at least 3 metres and a
third farther than the shortest way. When several people walk round the same
thing, that thing shuts a passage. Move it.

The same command shows how people react, also without pictures. The goals `to TAG`
and `bash TAG` have the player walk up to a resident and strike them. The option
`--class jedi` puts a lightsaber into the player's hand.

```bash
kjk playthrough tsl 301nar "wait 10s; to kjkl_gam_bith; bash kjkl_gam_bith; wait 10s" --goal-seconds 10 --keep-going --god --class jedi --profile my.toml
```

The console commands `ui face to TAG` and `ui walk to TAG` follow a person while
a film is recorded (`docs/UI.md`).
With `KJK_LIFE_LOG` a script can also wait for somebody. `await
/life/kjkl_dock_2 == Lift` waits until that one lifts a box, and `await
/life/seconds >= 200` waits until the area is 200 seconds old. Films that begin
like this show the same moments every time.
