# Progress — `tar_m09aa` (Taris - Sith Base)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 35 |
| Active choreography assigned | 6 |
| `do_not_touch` | 29 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m09aa (35 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_receptioni091` | Receptionist | `work_console` | tense | The receptionist works the reception terminal at the base entrance and watches visitors with a tense, nervous air. |
| `c32_duros` | Duros | `casual_idle_variety` | subdued | Duros waits in his interrogation cell and greets the visitor in a calm, subdued manner, grateful for the help he was given before. |
| `c28_sithtech2` | Technician | `inspect_prop` | tense | This Sith technician stands a step short of a security terminal and studies it with a tense air. |
| `c29_sithtech` | Technician | `work_console` | focused | This Sith technician works a security terminal in the base's security room with focused attention. |
| `c30_sithtech` | Technician | `work_console` | casual | This Sith technician works a security terminal in a routine, casual manner. |
| `c31_sithtech2` | Technician | `inspect_prop` | subdued | This Sith technician watches a security terminal from a few paces away in a quiet manner. |

## Flagged for Neon

- Duros is still caged in the interrogation cell ("Please, release me from my cage"). The
  cell is not a seat and examining it from the inside would look odd, so he keeps
  `casual_idle_variety` in a subdued tone.
- Technician c28 stands 2.65 m from its security terminal and technician c31 stands 3.31 m
  from theirs, just beyond the 2.5 m `work_console` range, so both inspect the same terminals
  from nearby instead of working them.
- The 29 `do_not_touch` NPCs are all `LOCK:SCRIPTED` (Sith troopers, sentry droids, the shield
  technician, the Sith captain) or non-humanoid (blaster turrets, the assault droid, the
  medical droid, the rusted sentry).
