# Progress — `sta_m45ab` (Star Forge - Deck 2)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 12 |
| Active choreography assigned | 2 |
| `do_not_touch` | 10 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK sta_m45ab (12 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c07_sta45b_malak` | Darth Malak | `meditate` | `subdued` | Darth Malak stands in dark contemplation at the heart of the Star Forge, the looming final adversary held still. |
| `c08_sithmaster` | Sith Master | `guard_watch` | `focused` | A Sith Master keeps a focused guard post aboard the Star Forge deck. |

The ten turrets are all `LOCK:SCRIPTED` and run ForceMove and animation scripts, so they stay
with the engine. Darth Malak and the Sith Master are more than four meters apart, so no pair
was formed.

## Flagged for Neon

- Darth Malak is given `meditate`. The brief describes that preset for a Jedi in a quiet
  setting, but Malak is a Sith lord and the Star Forge is a factory deck, so this is a
  deliberate characterful choice: a still, contemplative presence for the final adversary.
  If Neon prefers a more active boss idle, `guard_watch` or `casual_idle_variety` would also
  validate; a visual check would confirm the meditation pose reads well for Malak.