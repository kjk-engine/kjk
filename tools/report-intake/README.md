# Report intake

Players sometimes post malware and phishing in kjk's GitHub issues and Discord threads. The two scripts in this folder let AI agents fetch players' bug reports without running anything a player sent.

`intake.py` is the only way an agent downloads a player's file. It downloads only files attached to a GitHub issue or a Discord message. It keeps a file only if it is a kjk report zip, a kjk save, a picture, a video or a text file. A report zip passes only if every file inside it is one that kjk itself writes into a report. The script refuses every other file and keeps nothing of it. Kept files go to `~/kjk-player-files/`, and the script unpacks each report there.

`guard-player-files.py` is a Claude Code hook. It runs before every shell command and web fetch, and it refuses three things:
1. Downloading a GitHub or Discord attachment in any way other than `intake.py`.
2. Any command on `~/kjk-player-files` that does more than read, copy or delete the files there.
3. Downloading anything from a file-sharing site or a link shortener.

The hook also refuses a command that names a player's file or an attachment link and uses `$(...)`, backticks or `<(...)`, because those hide a second command inside the first.

`SKILL.md` tells the agent how to use the script.

## Install for your agents

Run these steps from your main kjk checkout, not from a worktree, so that the link still works after the worktree is removed.

1. Link this folder into your Claude skills.

   ```
   mkdir -p ~/.claude/skills
   ln -s "$PWD/tools/report-intake" ~/.claude/skills/report-intake
   ```

2. Add the hook to `~/.claude/settings.json`, inside `"hooks"`, in the `"PreToolUse"` list.

   ```json
   {
     "matcher": "Bash|WebFetch",
     "hooks": [
       {
         "type": "command",
         "command": "python3 -I \"$HOME/.claude/skills/report-intake/guard-player-files.py\"",
         "timeout": 10
       }
     ]
   }
   ```

3. Start a new Claude Code session, so that it loads the skill and the hook.

4. Check that the hook works. Ask your agent to run `unzip -l ~/kjk-player-files/test.zip`. The hook refuses the command.

## Limits

- Only Claude Code runs the hook. Agents on other providers, such as Codex, only follow the text in `SKILL.md`.
- The hook reads the text of each command. A command written to hide what it runs can get past it, for example with a wildcard in the folder name or a file copied out of the folder first. Claude Code's sandbox mode is the stronger protection.
- The hook also refuses some harmless commands. One example is a `git` command whose message names the players' folder. Run such a command without the folder name, or write the message to a file first.
- A zipped save folder from a player is refused, because it is not a kjk report. A person looks at those.
