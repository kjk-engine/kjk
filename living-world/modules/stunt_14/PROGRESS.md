# Progress — `stunt_14` (Untitled)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 17 |
| Active choreography assigned | 3 |
| `do_not_touch` | 14 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK stunt_14 (17 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_stunt14_malak` | Darth Malak | `casual_idle_variety` | tense | Darth Malak stands on the command deck of the Leviathan with a tense, menacing presence while his officers work around him. |
| `c01_stunt14_saul` | Admiral Saul Karath | `casual_idle_variety` | focused | Admiral Saul Karath keeps a focused, commanding air on the command deck where his officers staff the consoles. |
| `c14_stunt14_droid_fixer` | Utility Droid | `casual_idle_variety` | focused | The utility droid stands among the war droids in the hangar bay, keeping a focused, dutiful air. |

## Flagged for Neon

- The utility droid is named "droid_fixer" and stands among the war droids, but no machinery
  or repairable prop lies within 2.5 m, so `tinker_repair` was not available and the droid
  keeps `casual_idle_variety`.
- Darth Malak and Admiral Saul Karath are cutscene leads. The only nearby placeable for each
  is a computer panel beyond range or an invisible conversation marker, so neither got a prop
  preset; both keep `casual_idle_variety` with distinct tones.
- The nine Sith Lieutenants and four War Droids are all `LOCK:SCRIPTED` and stay
  `do_not_touch`, along with Darth Bandon.
