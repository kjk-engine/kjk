# The template `mount`

The template `mount` makes a mod in which characters can ride banthas. The banthas keep their own bodies, health and scripts.

## The files

| File | What it does |
| --- | --- |
| `records/bantha.rec.toml` | The creatures that characters can ride, how fast they go, how long they can charge and where the riders sit. |
| `records/ride_bantha.rec.toml` | The pose of the riders. Their thighs are far apart, because the back of a bantha is broad. |

## What to change first

1. The speeds and the time of the charge.
2. The creatures. Add the name of a creature's template to `creatures`, and change the size and the places of the seats for its body. For a narrow animal, use the pose `kjk.vehicles:anim/ride_upright`. A creature can be in only one such record. An enemy lets nobody ride it.

`kjk mod guide vehicles` describes every field.

## See the result

`kjk mod check .` says when a name or a value is wrong.

In KOTOR, three banthas stand in the second part of the Dune Sea on Tatooine. Add the mod to a profile and start the game next to them with this command. Write the name of the profile in place of PROFILE.

```sh
kjk --profile PROFILE play --stage tat_m18ab --at 134.0,152.5,86.0,90
```

Stand next to a bantha and press the use key to get on. Press it again to get off. The forward key makes the bantha trot, the brake key makes it walk and the boost key makes it charge.
