# Progress — `unk_m43aa` (Unknown World - Rakatan Settlement)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 33 |
| Active choreography assigned | 27 |
| `do_not_touch` | 6 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK unk_m43aa (33 assignments, 0 warnings)` |

### Active assignments

The settlement is a war camp of the Black Rakata tribe. Twenty-three of the twenty-seven
eligible NPCs are armed Rakata warriors, so they stand guard. Two are the tribe's notable
figures and idle instead, and two warriors form a pair.

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c09_unk43_blk1` | Rakatan Elite Warrior | `guard_watch` | `tense` | Holds the Temple approach in a war camp. |
| `c10_unk43_blk2` | Rakatan Elite Warrior | `guard_watch` | `focused` | Holds the Temple approach beside the first elite. |
| `c01`–`c06`, `c13`–`c17`, `c20`–`c23`, `c26`–`c31`, `c30` | Black Rakata warriors | `guard_watch` | varied | The posed guard line and scattered warriors hold the settlement. Tones are spread across `tense`, `focused`, `subdued`, and `casual`. |
| `c18_unk43_blkwanderer` | Black Rakata warrior | `pair_conversation` | `tense` | Faces another warrior 1.6 m apart and confers about the war. |
| `c19_unk43_blkwanderer` | Black Rakata warrior | `pair_conversation` | `tense` | Faces the first warrior and joins the conferral. |
| `c11_unk43_rakstory` | Loremaster Gjarshi | `casual_idle_variety` | `focused` | Greets the player and offers the tribe's histories; not posted as a guard. |
| `c12_unk41_rakfan` | Luo | `casual_idle_variety` | `casual` | Admires the player and hopes to be taught; stands as a follower, not a guard. |

### `do_not_touch`

| `npc_id` | Character | Reason |
|---|---|---|
| `c00_unk43_theone` | The One | The tribe leader drives the Temple plot; his script owns his animation. |
| `c25_unk43_redpris` | Elder Warrior | A rescued Elder thanks the player after the fight; his script owns his beat. |
| `c07`, `c08`, `c24`, `c32` | Young Rancors | Non-humanoid beasts; the humanoid idle does not apply. |

## Flagged for Neon

- The twenty-three armed Rakata warriors all stand guard, which fits a war-camp settlement
  where many face east in a posed line. If the scene wants some of them to read as idle
  inhabitants rather than posted guards, a few could move to `casual_idle_variety`. The
  validator raised no crowd warning because no three warriors sit within 5 m of each other;
  the tightest cluster is the `c18`/`c19` pair at 1.6 m.
- Several warriors stand within reach of a zone controller or supply prop (`c03`, `c21`, `c22`
  near zone controllers; `c16` near a food pile; `c17` near wicker bins), but they are warriors
  rather than technicians, so `guard_watch` was chosen over `work_console` or `inspect_prop`.
  If a warrior should tend a station, the prop distance allows it.
- Loremaster Gjarshi and Luo are the tribe's notable figures and idle instead of standing
  guard. If either should be more present, a distinct beat may suit them.