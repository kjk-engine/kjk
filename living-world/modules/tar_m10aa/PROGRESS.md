# Progress — `tar_m10aa` (Taris - Black Vulkar Base)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 26 |
| Active choreography assigned | 3 |
| `do_not_touch` | 23 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m10aa (26 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c04_tar10_vulkbar` | Vulkar Bartender | `merchant_attend` | `casual` | Attends the bar at the Black Vulkar base from behind the counter. |
| `c07_vulkarcook` | Vulkar Cook | `casual_idle_variety` | `focused` | Works in the base kitchen beside the storage boxes, preparing food. |
| `c21_pooldroid` | Pool Droid | `casual_idle_variety` | `focused` | A working droid busy carrying out its programmed instructions. |

## Flagged for Neon

- The Pool Droid uses an astromech body (`c_drdastro`), yet the scene dump tags it humanoid
  and eligible. I gave it a focused casual idle as a working droid. If the engine's native
  droid animation owns it, `do_not_touch` may be the better call.
- The Vulkar cook is silent and the kitchen has no clear cooking-station prop. The metal
  boxes (3.4–4.1 m) and the zone controller (2.1 m) are nearby scenery. If the kitchen has a
  defined station, an `inspect_prop` or `work_console` beat may suit the cook better.
- The Black Vulkars, the sentry, patrol and bouncer droids, the defense turrets, and the
  waitress are locked by scripts or non-humanoid, so they stay `do_not_touch`.