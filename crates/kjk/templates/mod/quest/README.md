# {{NAME}}

This mod adds a small quest to {{GAME_NAME}}. The character Daro Venn asks for a medpac and pays for it. He stands here: {{PLACE}}. kjk made the mod from the template `quest`.

## The files

| File | What it does |
| --- | --- |
| `records/quests.rec.toml` | The quest's name and its entries in the journal. |
| `records/character.rec.toml` | The character: his name, his looks and the place where he stands. |
| `records/conversation.rec.toml` | Everything that he and the player can say. |
| `override/{{BASE}}_wait.nss` | Decides whether the quest runs. |
| `override/{{BASE}}_has.nss` | Decides whether the player has a medpac. |
| `override/{{BASE}}_pay.nss` | Takes the medpac and pays the player. |
| `override/{{BASE}}_done.nss` | Decides whether the quest is finished. |

kjk compiles the `.nss` files when it loads the mod.

## How the quest works

1. The player says "I will bring you one." The line after it writes entry 10 into the journal.
2. The player comes back with a medpac and says "Here it is." The line after it writes entry 90 and runs the script `{{BASE}}_pay`.
3. Entry 90 has `End = 1`, so the journal moves the quest to the finished ones.

## What to change first

1. The quest's name and texts in `records/quests.rec.toml`.
2. The lines in `records/conversation.rec.toml`.
3. The thing that the character wants. It is the item `g_i_medeqpmnt01` in the scripts `{{BASE}}_has` and `{{BASE}}_pay`.
4. The reward. The script `{{BASE}}_pay` adds the credits and the experience points. To add an item too, write the line `CreateItemOnObject("name_of_item", oPlayer);` at its end. The name is the item's template, which can be a new item of this mod.
5. The place and the looks of the character in `records/character.rec.toml`.

A script's name has at most 16 characters, without `.nss`.

## See the result

These commands run the conversation without a window. They print every line, every script and every journal entry. The first one accepts the quest. The second one starts with the quest accepted and a medpac in the party's inventory.

```sh
kjk mod try {{HERE}} --talk {{BASE}} --picks 1
kjk mod try {{HERE}} --talk {{BASE}} --picks 1 --quest {{BASE}}=10 --give g_i_medeqpmnt01
```
