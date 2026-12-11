# Progress — `danm14ae` (Dantooine - Crystal Cave)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 9 |
| Active choreography assigned | 0 |
| `do_not_touch` | 9 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK danm14ae (9 assignments, 0 warnings)` |

### Active assignments

No active choreography was assigned in this module. Every NPC is either locked or a static
scene element.

The eight Kinrath are `LOCK:SCRIPTED` and run MoveToObject and animation scripts. The one
eligible NPC, `c08_dan14_deadman` (named "Mandalorian"), is the dead man the cave scene is
built around. It carries no dialogue, and a "Remains" container sits half a meter from it.
A corpse is best left to the engine, so it stays `do_not_touch`.

## Flagged for Neon

- `c08_dan14_deadman` is a humanoid corpse with no dialogue. I left it to the engine rather
  than giving it an idle preset, since animating a lying body would read oddly. If Neon wants
  the dead man to be a discoverable, subtly animated scene element instead, it could take
  `casual_idle_variety`, but that needs a visual check.