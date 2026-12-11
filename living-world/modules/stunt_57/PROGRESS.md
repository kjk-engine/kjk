# Progress — `stunt_57` (Untitled)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 5 |
| Active choreography assigned | 5 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK stunt_57 (5 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_yoda` | Vandar | `casual_idle_variety` | subdued | Vandar stands at the Cross of Glory ceremony in a calm, subdued manner, honoring the hero on behalf of the Jedi Council. |
| `c01_dodonna` | Dodonna | `casual_idle_variety` | focused | Admiral Dodonna stands at the ceremony with a focused, proud air as she bestows the Cross of Glory on the hero. |
| `c02_jedicounf` | Jedi | `guard_watch` | focused | The Jedi Council member stands as part of the honor guard at the ceremony and watches the proceedings with focus. |
| `c03_jedicounm` | Jedi | `guard_watch` | subdued | The Jedi Council member stands quietly as part of the honor guard at the ceremony. |
| `c04_jedimemf` | Jedi | `guard_watch` | casual | The Jedi Master stands a relaxed watch as part of the honor guard at the ceremony. |

## Flagged for Neon

- This module stages the ending Cross of Glory ceremony. All five figures face the same
  direction toward the hero, so no pair or trio presets were used; everyone addresses the
  hero rather than each other.
- The figure named Vandar uses Yoda's rig (n_yoda001). The name comes from the scene dump.
- The three Jedi Council members are armed and stand in a row like an honor guard, so they
  got `guard_watch` with distinct tones. If Neon prefers them to confer instead, a
  `trio_huddle` is geometrically valid because all three stand within 1.17 m to 2.23 m of
  each other.
