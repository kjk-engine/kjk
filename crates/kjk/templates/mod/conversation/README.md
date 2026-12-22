# {{NAME}}

This mod adds a character with a conversation to {{GAME_NAME}}. The character's name is Daro Venn, and he stands here: {{PLACE}}. kjk made the mod from the template `conversation`.

## The files

| File | What it does |
| --- | --- |
| `records/character.rec.toml` | The character: his name, his looks and the place where he stands. |
| `records/conversation.rec.toml` | Everything that he and the player can say. |
| `override/{{BASE}}_gift.nss` | A script that a line of the conversation runs. The player gets 100 credits. |
| `override/{{BASE}}_met.nss` | A script that decides which line comes first. |

kjk compiles the `.nss` files when it loads the mod.

## What to change first

1. The lines in `records/conversation.rec.toml`.
2. The character's name and looks in `records/character.rec.toml`.
3. The place. It is the second record in `records/character.rec.toml`.
4. The scripts. `docs/modding-sdk/tier1-spec.md` describes scripts in mods.

A script's name has at most 16 characters, without `.nss`.

## See the result

This command runs the conversation without a window and prints every line and every script that ran. `--picks 1` always chooses the player's first answer.

```sh
kjk mod try {{HERE}} --talk {{BASE}} --picks 1
```
