# Progress — `852nih` (Ravager - Bridge)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 29 |
| Active choreography assigned | 28 |
| `do_not_touch` | 1 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 852nih (29 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_g_sithcomm01` | Nihilus Slave | `injured_or_exhausted` | `subdued` | Nihilus's slave is a drained Force zombie, and he stands half-dead with a vacant stare at his console station. |
| `c01_g_sithcomm01` | Nihilus Slave | `injured_or_exhausted` | `subdued` | Nihilus's slave is a drained Force zombie, and he stands half-dead with a vacant stare at his console station. |
| `c02_g_sithcomm01` | Nihilus Slave | `injured_or_exhausted` | `subdued` | Nihilus's slave is a drained Force zombie, and he stands half-dead with a vacant stare at his console station. |
| `c03_g_sithcomm01` | Nihilus Slave | `injured_or_exhausted` | `subdued` | Nihilus's slave is a drained Force zombie, and he stands half-dead with a vacant stare at his console station. |
| `c04_g_sithcomm01` | Nihilus Slave | `injured_or_exhausted` | `subdued` | Nihilus's slave is a drained Force zombie, and he stands half-dead with a vacant stare at his console station. |
| `c05_g_sithcomm01` | Nihilus Slave | `injured_or_exhausted` | `subdued` | Nihilus's slave is a drained Force zombie, and he stands half-dead with a vacant stare at his console station. |
| `c06_g_sithcomm01` | Nihilus Slave | `injured_or_exhausted` | `subdued` | Nihilus's slave is a drained Force zombie, and he stands half-dead with a vacant stare at his console station. |
| `c07_g_sithcomm01` | Nihilus Slave | `injured_or_exhausted` | `subdued` | Nihilus's slave is a drained Force zombie, and he stands half-dead with a vacant stare at his console station. |
| `c08_g_sithcomm01` | Nihilus Slave | `injured_or_exhausted` | `subdued` | Nihilus's slave is a drained Force zombie, and he stands half-dead with a vacant stare at his console station. |
| `c09_g_sithcomm01` | Nihilus Slave | `injured_or_exhausted` | `subdued` | Nihilus's slave is a drained Force zombie, and he stands half-dead with a vacant stare at his console station. |
| `c10_g_sithcomm01` | Nihilus Slave | `injured_or_exhausted` | `subdued` | Nihilus's slave is a drained Force zombie, and he stands half-dead with a vacant stare at his console station. |
| `c11_g_sithcomm01` | Nihilus Slave | `injured_or_exhausted` | `subdued` | Nihilus's slave is a drained Force zombie, and he stands half-dead with a vacant stare at his console station. |
| `c13_g_sithtroop02` | Sith Elite Trooper | `guard_watch` | `tense` | A Sith Elite Trooper stands watch on the bridge of the Ravager. |
| `c14_g_sithtroop02` | Sith Elite Trooper | `guard_watch` | `focused` | A Sith Elite Trooper stands watch on the bridge of the Ravager. |
| `c15_g_sithtroop02` | Sith Elite Trooper | `guard_watch` | `tense` | A Sith Elite Trooper stands watch on the bridge of the Ravager. |
| `c16_g_sithtroop02` | Sith Elite Trooper | `guard_watch` | `focused` | A Sith Elite Trooper stands watch on the bridge of the Ravager. |
| `c17_g_sithtroop02` | Sith Elite Trooper | `guard_watch` | `focused` | A Sith Elite Trooper stands watch on the bridge of the Ravager. |
| `c18_g_sithtroop02` | Sith Elite Trooper | `guard_watch` | `tense` | A Sith Elite Trooper stands watch on the bridge of the Ravager. |
| `c19_g_sithtroop03` | Sith Heavy Trooper | `guard_watch` | `focused` | A Sith Heavy Trooper stands watch on the bridge of the Ravager. |
| `c20_g_sithtroop03` | Sith Heavy Trooper | `guard_watch` | `tense` | A Sith Heavy Trooper stands watch on the bridge of the Ravager. |
| `c21_g_sithtroop03` | Sith Heavy Trooper | `guard_watch` | `tense` | A Sith Heavy Trooper stands watch on the bridge of the Ravager. |
| `c22_g_sithtroop03` | Sith Heavy Trooper | `guard_watch` | `tense` | A Sith Heavy Trooper stands watch on the bridge of the Ravager. |
| `c23_g_sithtroop03` | Sith Heavy Trooper | `guard_watch` | `focused` | A Sith Heavy Trooper stands watch on the bridge of the Ravager. |
| `c24_g_sithtroop03` | Sith Heavy Trooper | `guard_watch` | `focused` | A Sith Heavy Trooper stands watch on the bridge of the Ravager. |
| `c25_darkjedi` | Dark Jedi{Female} | `guard_watch` | `focused` | A Dark Jedi serves Nihilus and stands watch on the bridge of the Ravager. |
| `c26_darkjedi` | Dark Jedi{Female} | `guard_watch` | `subdued` | A Dark Jedi serves Nihilus and stands watch on the bridge of the Ravager. |
| `c27_darkjedi` | Dark Jedi{Male} | `guard_watch` | `tense` | A Dark Jedi serves Nihilus and stands watch on the bridge of the Ravager. |
| `c28_darkjedi` | Dark Jedi{Male} | `guard_watch` | `focused` | A Dark Jedi serves Nihilus and stands watch on the bridge of the Ravager. |

## Flagged for Neon

- The twelve Nihilus slaves use the `n_forcezombie` body and their inspection line reads "he
  looks half-dead," so they received `injured_or_exhausted` with a `subdued` tone. This makes
  them a deliberately uniform, weary cluster, which is honest for drained crew. Each slave
  stands at a floor-mount computer panel, but those panels are not useable, and the vacant
  stare suggests the slaves are not actively working, so I chose `injured_or_exhausted` over
  `work_console`.
- The four Dark Jedi are Force users, but the bridge is a warship bridge rather than a quiet,
  contemplative setting, so they received `guard_watch` as Sith warriors on watch instead of
  `meditate`. Neon may prefer `meditate` if the bridge reads as contemplative in play.
- The only mutually facing pair on the bridge is the Sith Heavy Trooper `c19_g_sithtroop03`
  and the Dark Jedi `c27_darkjedi` (2.4 m apart). Because the bridge is a military scene with
  no dialogue between them, I left both as `guard_watch` rather than forming a
  `pair_conversation`.
- Darth Nihilus (`c12_darthnihilus`) is `[LOCK:SCRIPTED]` and stays `do_not_touch`; his move
  and faction-change routines own his animation.