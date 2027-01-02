# AI credit check

No commit, pull request or branch name in this repository names an AI tool as its author. `ai_credit.py` checks this. It needs Python 3.9 or newer.

## On GitHub

The workflow `ai-credit` runs on every pull request whose branch is in this repository. It reads the title, the description, the branch name and the message of each commit made since 2026-12-29. It does not run on pull requests from forks.

## On your own machine

1. Install the script and its git hooks in a folder of your own. The command prints the folder of the hooks.

   ```
   python3 tools/ai-credit/ai_credit.py install ~/.agents/ai-credit
   ```

2. Let git use the hooks in every repository.

   ```
   git config --global core.hooksPath ~/.agents/ai-credit/hooks
   ```

3. A clone with its own `core.hooksPath` ignores the global setting. This repository is one, after `cargo xtask hooks`. Run these two commands in such a clone. The installed hooks then also run the hooks of the clone.

   ```
   git config aicredit.hookspath .githooks
   git config core.hooksPath ~/.agents/ai-credit/hooks
   ```

The hooks remove credit lines from each commit message. They refuse a push when the branch is named after an AI tool, or when one of your own new commits still has a credit line.

A wrapper around `gh` can run `ai_credit.py gh -- <arguments of gh>` first. The script ends with an error when the text of a pull request, an issue, a comment or a release has a credit line.
