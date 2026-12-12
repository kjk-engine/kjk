# Progress — `702kor` (Korriban - Sith Academy)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 20 |
| Active choreography assigned | 3 |
| `do_not_touch` | 17 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 702kor (20 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c09_sithassassin` | Sith Assassin | `guard_watch` | tense | Stands armed watch in the academy corridor near a fallen Sith soldier. |
| `c10_sithassassin` | Sith Assassin | `guard_watch` | tense | Stands armed watch in the academy corridor near a fallen Sith soldier. |
| `c19_vash` | Master Lonna Vash | `inspect_prop` | subdued | Stands beside the cage holding the dead Jedi in her chamber. |

## Flagged for Neon

- Master Lonna Vash is a Jedi, so `meditate` was an alternative reading. She gets
  `inspect_prop` instead because the cage holding the dead Jedi sits 0.1 m in front of her
  and is the most notable feature of her chamber.
- The two Sith Assassins carry no dialogue. They are armed Sith warriors, so they get guard
  watches with a tense tone.
- Eleven free Tuk'ata beasts are [NON-HUMANOID] and stay `do_not_touch`. The five caged
  starving Tuk'ata are [LOCK:SCRIPTED] and also stay `do_not_touch`.
- Darth Sion is [LOCK:SCRIPTED] and stays `do_not_touch`; his entrance script owns him.
