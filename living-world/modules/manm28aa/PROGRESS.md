# Progress — `manm28aa` (Manaan - Hrakert Station)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 37 |
| Active choreography assigned | 0 |
| `do_not_touch` | 37 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK manm28aa (37 assignments, 0 warnings)` |

### Active assignments

No active choreography was assigned in this module. Every NPC is either locked, a droid, a
non-humanoid Selkath, or a corpse.

The station is filled with patrol droids and assault droids that run attack scripts, and with
Insane Selkath that carry non-humanoid rigs. The one eligible NPC, `c15_man28_deadjed`
(named "Jedi"), is a dead Jedi lying beside his own Remains container, with no dialogue.
A corpse is best left to the engine, so it stays `do_not_touch`.

## Flagged for Neon

- The dead Jedi (`c15_man28_deadjed`) is humanoid but carries no dialogue and a Remains
  container sits 0.7 m from him, so he was left `do_not_touch` with an explicit corpse
  rationale rather than the formulaic one. If Neon wants the body to be a discoverable,
  subtly animated scene element, it could take `casual_idle_variety`, but that needs a
  visual check.
