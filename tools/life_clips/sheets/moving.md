# On the move

Every time is in seconds from the clip's beginning. Left and right are the character's own.

## turn_l and turn_r (loops, 2.2 s)

The character turns on the spot to the left or to the right. The game turns the body by 110 degrees a second for as long as the clip is played. The clip has the steps.

What touches what: one foot always stands on the ground while the body turns over it. In the clip that foot therefore turns against the body. Each foot stands for 0.45 s of every 0.73 s. Then its heel comes up by 24 degrees, the foot goes 7.5 cm high, and it is set down 40 degrees farther round.

| | |
|---|---|
| All the time | The head is turned 31 to 37 degrees ahead of the body and looks down a little. The chest is 11 degrees ahead of the hips. |
| Each step | The hips go 3.4 cm over the foot that stands. They turn faster while a foot is in the air, and they sink by 1.2 cm as it lands. The arms swing a little from the turn. |

The clip is so short because a turn takes 1.6 s at most.

Who carries something has clips of their own with the same steps: `crate_turn_l` and `crate_turn_r` (working.md), and `bowl_turn_l` and `bowl_turn_r` (meals.md). The chest then turns half as far ahead of the hips.

References:
- https://www.youtube.com/watch?v=JrUy1tTEwvI&t=1s A figure turns round. The head goes first (0:00.9), the chest follows (0:01.1), then one foot steps round (0:01.4) and the other one follows (0:02.4).
- https://www.youtube.com/watch?v=EoG7RPUUgpA&t=5s A man turns to a door in small steps (0:05.4 to 0:06.1). His head is at the door before his feet are.

## flee_look (loop, upper body only, 5.87 s)

The upper body of somebody who runs away and looks back twice. The legs come from the game's own run. The clip is eight cycles of that run long.

What touches what: nothing. Both arms pump with bent elbows against the legs.

| | |
|---|---|
| 0.0 to 1.0 | The chest leans 20 degrees ahead. The eyes are on the way. |
| 1.0 to 2.3 | The head turns 84 degrees back over the left shoulder, and the chest turns 15 degrees with it. The character comes up a little while it looks. |
| 2.4 to 3.9 | It leans into the run again and looks for a way to the right. |
| 3.9 to 4.9 | It looks back a second time, for a shorter moment. |

References:
- https://www.youtube.com/watch?v=cVjIqr8CTtQ&t=269s The walk that is called "Emergency". The elbows are bent, the arms swing wide, and the mouth is open.
- https://www.youtube.com/watch?v=oRQyu66zGE4&t=12s People run from a loud bang at Times Square. Some of them turn their heads back while they run.

## walk_look (loop, upper body only, 10.8 s)

The upper body of somebody who gets away without running. The legs come from the game's own walk. The clip is nine cycles of that walk long.

What touches what: the left hand wipes the mouth once, at 7.8. Nothing else touches anything.

| | |
|---|---|
| All the time | The shoulders are up. The elbows are bent, and the fists swing short beside the ribs. The breath is fast. |
| 1.2 to 3.2 | The head turns 80 degrees back over the right shoulder and stays there for 0.7 s. |
| 4.3 to 5.0 | It looks to both sides ahead. |
| 5.6 to 6.7 | It looks back again, shorter and less far. |
| 7.3 to 8.4 | The left hand wipes the mouth. |

References:
- https://www.youtube.com/watch?v=cVjIqr8CTtQ&t=253s The walk that is called "Being Chased" (4:13.5 to 4:16). The man looks back over his shoulder while the bent arms swing on.
- https://www.youtube.com/watch?v=cVjIqr8CTtQ&t=298s The walk that is called "Trying To Hide" (4:58.5 to 5:02). The head goes from one side to the other, and the body stays low.

## walk_hurt (loop, upper body only, 10.8 s)

The upper body of somebody who was struck down and gets away on foot. The legs come from the game's own walk. The simulation slows this person down by 35%. The clip is nine cycles of that walk long.

What touches what: the left hand lies on the right ribs all the time. Nothing else touches anything.

| | |
|---|---|
| All the time | The upper body is bent forward 45 degrees and to the hurt right side. The head hangs. The right arm hangs loose and swings 10 cm. |
| Each second step | The right foot lands, and the upper body gives way for half a second. It goes down by 7 degrees and to the right by 5 degrees, which looks like a limp. |
| 2.5 to 3.1 | It looks up and ahead to the right, to see where it goes. |
| 5.1 to 6.0 | The pain is worse for a moment. It bends to 55 degrees, the hand presses the ribs, and the mouth opens. |
| 7.3 to 7.9 | It looks up again, to the left. |

References:
- https://www.youtube.com/watch?v=cVjIqr8CTtQ&t=347s The walk that is called "Sick" (5:47.3 to 5:51). The trunk is bent, both arms are pressed on the belly, the head hangs, and the body hardly moves above the short steps.
- https://www.youtube.com/watch?v=cVjIqr8CTtQ&t=103s The walk that is called "Sore Back" (1:43.4 to 1:46.8). One hand is on the place that hurts, the other arm hangs and swings a little, and each second step hurts.

## out_of_breath (once, 2.6 s)

The character has run and stops. It bends down with both hands on its thighs, breathes, looks up and stands up.

What touches what: both feet stand. Both hands are on the thighs from 0.5 to 1.65 and take the weight of the upper body.

| | |
|---|---|
| 0.0 to 0.55 | The hips go back and the upper body bends 60 degrees. The hands reach the thighs, the right one first. |
| 0.5, 1.1 and 1.7 | Three hard breaths. The shoulders go up fast in 0.2 s and sink in 0.4 s. |
| 1.05 to 1.4 | The head comes up and looks at the one it ran to. |
| 1.65 to 2.3 | It pushes itself up. |

References:
- https://www.youtube.com/watch?v=DHxJIfbzOYA&t=8s A tired woman stops, bends down and puts both hands on her thighs with the elbows out (0:08 to 0:10, and again at 0:18). She is seen from the front and from the side.
- https://www.youtube.com/watch?v=Dr4I1Xbm-8Q&t=5s A lesson about breathing. The chest grows, the shoulders lift after it (0:08), and the head goes up with them (0:12).

## tell_back (once, 4.4 s)

The character tells what it has seen. It points back over its right shoulder twice and shows with both hands how it was.

What touches what: the left foot stands all the time. The right foot steps back at 0.66 and comes home at 2.34. The right hand is on the chest at 3.62.

| | |
|---|---|
| 0.3 to 1.1 | The right thumb goes over the shoulder. The head turns 62 degrees after it and comes back. |
| 1.3 to 2.0 | The whole right arm points back and jabs once. The chest turns 32 degrees with it. |
| 2.3 to 3.4 | Both open hands go down and up in front of the belly, a little apart in time. The head shakes with them. |
| 3.45 to 3.9 | A deep breath with a hand on the chest. |
| 3.75 to 4.4 | The arms sink. |

References:
- https://www.youtube.com/watch?v=y1vZZOHPPc8&t=64s A figure points to the side with a stretched arm and turns the head after it (1:04.4 to 1:06).
- https://www.youtube.com/watch?v=5FcGh7xby80&t=3s A man points away to the side in the middle of a quarrel and looks at the other one again (0:03.0 to 0:03.4).
