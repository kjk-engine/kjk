# Progress — `610dan` (Dantooine - Enclave Sublevel)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 47 |
| Active choreography assigned | 0 |
| `do_not_touch` | 47 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 610dan (47 assignments, 0 warnings)` |

### Active assignments

No active assignments. This module is the buried Enclave sublevel, and every NPC is either a
Laigrek beast, a script-locked droid, or a corpse, so none earns an active preset.

## Flagged for Neon

- The three eligible NPCs (`c43_g_dead_merc`, `c44_g_dead_merc2`, `c45_g_dead_merc2`) are Dead
  Mercenary corpses with no dialogue. Per the brief they stay `do_not_touch` and are flagged
  here for Neon, exactly as in Batch 2.
- The remaining forty-four NPCs are thirty-six Laigrek and Deadly Laigrek beasts (non-humanoid
  creatures, not shopkeepers, organizers, or hosts), six script-locked protocol droids, the
  script-locked salvager Jorran, and the script-locked Disciple. All stay `do_not_touch`.
- The module honestly ends with zero active NPCs because it is a beast-filled sublevel rather
  than a social space.
