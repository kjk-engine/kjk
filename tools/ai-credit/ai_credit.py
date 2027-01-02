#!/usr/bin/env python3
"""Keeps the names of AI tools out of commits, pull requests and branch names.

  ai_credit.py install DIR       copy this script and its git hooks to DIR
  ai_credit.py strip FILE        remove credit lines from a commit message
  ai_credit.py push              check a push (the input of git's pre-push hook)
  ai_credit.py gh [--stdin FILE] -- ARGS...
                                 check the text that a `gh` command would post
  ai_credit.py pull-request      check the pull request of a GitHub Actions run

README.md in this folder explains how to set it up on a machine.
"""

import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

# Commits from before the rule are left alone, so that older branches can still
# be pushed and merged.
START = "2026-12-29T00:00:00Z"

TOOLS = r"(?:claude|anthropic|codex|openai|chatgpt|gemini|antigravity|copilot|github copilot|opencode|cursor)"
MODELS = r"(?: (?:code|agent|cli|bot|opus|sonnet|haiku|fable|pro|neon|\d)[^<]*)?"
CREDIT = re.compile(
    # A person can be called Claude, so a name counts only when nothing but a
    # model's name comes after it.
    rf"^\W*co-authored-by:\s*(?:{TOOLS}{MODELS}\s*(?:<|$)|.*@(?:anthropic|openai|cursor)\.com)"
    rf"|^\W*(?:co-)?(?:generated|authored|written) (?:with|by|using) \[?{TOOLS}\b"
    r"|\[claude code\]\(https://claude\."
    r"|^\W*claude-session:"
    r"|^\W*https://claude\.ai/code/session",
    re.IGNORECASE,
)
BRANCH = re.compile(rf"^(?:{TOOLS}/|(?:claude|codex|gemini|copilot|chatgpt)[-_])", re.IGNORECASE)

HOOKS = """applypatch-msg pre-applypatch post-applypatch pre-commit pre-merge-commit
prepare-commit-msg commit-msg post-commit pre-rebase post-checkout post-merge pre-push
post-rewrite""".split()
# git runs these in place of a repository's own hooks. Each one runs the
# repository's own hook too. `aicredit.hookspath` names the folder of those when
# core.hooksPath itself points here.
HOOK = """#!/bin/sh
# Written by `ai_credit.py install`. Runs the repository's own hook and checks
# that no AI tool is named as an author.
unset GIT_CONFIG_PARAMETERS
here={here}
name=${{0##*/}}
own=$(git config --path aicredit.hookspath || git config --path core.hooksPath)
case $own in
  '' | "$here") own=$(git rev-parse --git-common-dir)/hooks ;;
esac
own=$own/$name
check() {{ {python} -I {script} "$@"; }}
case $name in
  pre-push)
    refs=$(cat)
    printf '%s\\n' "$refs" | check push || exit 1
    [ -x "$own" ] || exit 0
    printf '%s\\n' "$refs" | "$own" "$@"
    ;;
  prepare-commit-msg | commit-msg)
    if [ -x "$own" ]; then "$own" "$@" || exit; fi
    check strip "$1"
    ;;
  *)
    [ -x "$own" ] || exit 0
    exec "$own" "$@"
    ;;
esac
"""

GH_WRITES = {
    "pr": {"create", "new", "edit", "comment", "review", "merge", "close"},
    "issue": {"create", "new", "edit", "comment", "close"},
    "release": {"create", "new", "edit"},
    "api": None,
}


def credits(text):
    return [line.strip() for line in text.splitlines() if CREDIT.search(line)]


def refuse(problems):
    if problems:
        print("ai-credit: refused. Never name an AI tool as author, and never name a branch after one.", file=sys.stderr)
        for problem in problems:
            print(f"  {problem}", file=sys.stderr)
        sys.exit(1)


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True, encoding="utf-8").stdout


def strip(file):
    file = Path(file)
    lines = file.read_bytes().decode("utf-8", "surrogateescape").splitlines(keepends=True)
    kept = [line for line in lines if not CREDIT.search(line)]
    if kept != lines:
        file.write_bytes(("".join(kept).rstrip() + "\n").encode("utf-8", "surrogateescape"))


def push(lines):
    problems = []
    mine = git("config", "user.email").strip().lower()
    for line in lines:
        fields = line.split()
        if len(fields) != 4 or not fields[1].strip("0"):
            continue  # an empty line, or a branch that the push deletes
        name = re.sub(r"^refs/(heads|tags)/", "", fields[2])
        if BRANCH.search(name):
            problems.append(f"The name {name}. Rename it with `git branch -m <new name>`.")
        log = git("log", "-z", f"--since={START}", "--format=%h%n%ae%n%B", fields[1], "--not", "--remotes")
        for commit in filter(None, log.split("\0")):
            sha, email, message = commit.split("\n", 2)
            if email.lower() == mine or email.lower().endswith("@anthropic.com"):
                problems += [f"Commit {sha}: {credit}" for credit in credits(message)]
                if email.lower().endswith("@anthropic.com"):
                    problems.append(f"Commit {sha}: the author is {email}")
    refuse(problems)


def gh(args):
    stdin = None
    if args[:1] == ["--stdin"]:
        stdin, args = args[1], args[2:]
    args = args[1:]  # the "--"
    words = [arg for arg in args if not arg.startswith("-")]
    # An option such as `-R owner/repo` can come before the command.
    command = next((word for word in words if word in GH_WRITES), None)
    if command is None or (GH_WRITES[command] and not GH_WRITES[command] & set(words)):
        return
    texts = [stdin] if stdin else []
    problems = []
    for before, arg in zip(["", *args], args):
        value = re.sub(r"^(--?)?[\w\[\]-]+=", "", arg)
        problems += credits(value)
        if value.startswith("@") or re.match(r"(-F|--body-file|--notes-file|--input)$", before) or value != arg:
            texts.append(value.removeprefix("@"))
        ref = re.match(r"ref=refs/(?:heads|tags)/(.+)", arg)
        if ref and BRANCH.search(ref[1]):
            problems.append(f"The name {ref[1]}")
    for name in texts:
        try:
            text = Path(name).read_text(encoding="utf-8", errors="replace")
        except (OSError, ValueError):
            continue  # not a file
        problems += credits(text.replace("\\n", "\n"))  # JSON writes a new line as \n
    refuse(problems)


def pull_request():
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text(encoding="utf-8"))["pull_request"]
    problems = [f"The description: {credit}" for credit in credits(f"{event['title']}\n{event['body'] or ''}")]
    if BRANCH.search(event["head"]["ref"]):
        problems.append(f"The branch name {event['head']['ref']}")
    pages = subprocess.run(
        ["gh", "api", "--paginate", "--slurp", f"repos/{os.environ['GITHUB_REPOSITORY']}/pulls/{event['number']}/commits"],
        capture_output=True, text=True, check=True, encoding="utf-8",
    ).stdout
    for commit in (commit for page in json.loads(pages) for commit in page):
        if commit["commit"]["committer"]["date"] >= START:
            problems += [f"Commit {commit['sha'][:9]}: {credit}" for credit in credits(commit["commit"]["message"])]
    refuse(problems)


def install(folder):
    folder = Path(folder).expanduser().resolve()
    hooks = folder / "hooks"
    hooks.mkdir(parents=True, exist_ok=True)
    script = folder / "ai_credit.py"
    if Path(__file__).resolve() != script:
        shutil.copyfile(__file__, script)
    quoted = {
        "here": f"'{hooks.as_posix()}'",
        "python": f"'{Path(sys.executable).as_posix()}'",
        "script": f"'{script.as_posix()}'",
    }
    for name in HOOKS:
        hook = hooks / name
        hook.write_bytes(HOOK.format(**quoted).encode("utf-8"))
        hook.chmod(0o755)
    print(hooks.as_posix())


def main():
    sys.stdin.reconfigure(encoding="utf-8")
    command, args = (sys.argv[1:2] or [""])[0], sys.argv[2:]
    if command == "install" and len(args) == 1:
        install(args[0])
    elif command == "strip" and len(args) == 1:
        strip(args[0])
    elif command == "push":
        push(sys.stdin)
    elif command == "gh":
        gh(args)
    elif command == "pull-request":
        pull_request()
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
