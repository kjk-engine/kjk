#!/usr/bin/env python3
"""Claude Code hook that keeps players' files and links away from anything that runs.

It refuses three things:
1. Downloading a GitHub or Discord attachment in any way other than the report-intake script.
2. Any command on ~/kjk-player-files that does more than read, copy or delete the files there.
3. Downloading anything from a file-sharing site or a link shortener.

It reads only the text of each command, so a command written to hide what it runs can get past it.
"""
import json
import os
import re
import shlex
import sys

FOLDER = "kjk-player-files"
INTAKE = re.compile(r"(.*/)?(tools|\.claude/skills)/report-intake/intake\.py")
ATTACHMENT = re.compile(
    r"github\.com/(user-attachments|kjk-engine/kjk/files)/"
    r"|(cdn\.discordapp\.com|media\.discordapp\.net)/attachments/"
    r"|(objects|private-user-images)\.githubusercontent\.com"
    r"|github-production-user-asset",
    re.I,
)
SHARING_SITES = (
    "mediafire.com", "mega.nz", "mega.io", "dropbox.com", "dropboxusercontent.com", "drive.google.com",
    "gofile.io", "pixeldrain.com", "workupload.com", "catbox.moe", "transfer.sh", "wetransfer.com",
    "we.tl", "sendspace.com", "4shared.com", "anonfiles.com", "files.fm", "filebin.net",
    "krakenfiles.com", "uploadhaven.com", "bit.ly", "tinyurl.com", "is.gd", "cutt.ly", "rb.gy",
    "t.ly", "shorturl.at", "tiny.cc", "ow.ly", "rebrand.ly", "goo.gl",
)
HOST = re.compile(r"https?://(?:[^/\s@]+@)?([\w.-]+)|\b((?:[\w-]+\.)+[a-z]{2,})/", re.I)
# Programs that only read, copy or delete files. A command that names the players' folder may use only these.
READERS = {
    "cat", "head", "tail", "grep", "egrep", "fgrep", "ls", "file", "wc", "stat", "du", "shasum",
    "md5", "xxd", "hexdump", "od", "strings", "jq", "diff", "cmp", "sort", "uniq", "cut", "tr",
    "find", "zipinfo", "echo", "printf", "true", "cp", "rm", "mkdir", "kjk",
}
# Options that make an allowed program run another program.
RUNS_PROGRAM = re.compile(r"-(exec|execdir|ok|okdir)|--compress-program.*")
# Shell words that come before the program, and words that start a segment that runs nothing.
LEADING_WORDS = {"!", "if", "then", "elif", "else", "fi", "do", "done", "while", "until", "{", "}", "time"}
NOT_COMMANDS = {"for", "case", "select", "esac", "in"}
# Command substitution, backticks and process substitution hide a command inside an argument.
HIDDEN_COMMAND = re.compile(r"\$\(|`|<\(|>\(")

INTAKE_HINT = (
    "A player's attachment may be downloaded only with the report-intake skill, "
    "with the command python3 -I ~/.claude/skills/report-intake/intake.py <folder-name> '<url>'."
)
FOLDER_HINT = (
    "This command names ~/kjk-player-files, where players' files are kept. A command there may only read files, "
    "with cat, head, tail, grep, ls, file or wc, or copy or delete them. Nothing there may be run, opened or unpacked. "
    "Use the Read tool to look at a file, and run other commands separately."
)
HIDDEN_HINT = (
    "This command names a player's file or attachment and also uses $(...), backticks or <(...). "
    "Run each part as its own command."
)
SHARING_HINT = (
    "Downloads from file-sharing sites and link shorteners are refused, because malware is spread that way. "
    "If a player's post links there, tell the owner instead."
)


def flat(text):
    """The text without quotes and backslashes, so that "kjk-"player-files still reads as kjk-player-files."""
    return re.sub(r"[\"'\\]", "", text)


def segments(cmd):
    """Split a shell command into its simple commands, each a list of words.

    Quotes stay on the words, so a quoted ';' or '|' is an argument and not a separator.
    Raises ValueError when the quotes do not balance.
    """
    cmd = re.sub(r"\\[;&|()]", "_", cmd).replace("\n", " ; ")
    lexer = shlex.shlex(cmd, posix=False, punctuation_chars=True)
    lexer.whitespace_split = True
    lexer.commenters = ""
    parts, segment = [], []
    for word in lexer:
        if set(word) <= set(";&|()"):
            if segment:
                parts.append(segment)
            segment = []
        else:
            segment.append(word)
    if segment:
        parts.append(segment)
    return parts


def program(segment):
    """Return the index of the word that the segment runs, or None when it runs nothing."""
    for index, word in enumerate(segment):
        if re.match(r"^[A-Za-z_]\w*=", word) or word in LEADING_WORDS:
            continue
        return None if word in NOT_COMMANDS or word.startswith("#") else index
    return None


def is_intake(segment):
    index = program(segment)
    if index is None or not re.fullmatch(r"python3?(\.[0-9]+)?", os.path.basename(segment[index])):
        return False
    args = segment[index + 1:]
    while args and re.fullmatch(r"-[IuBEsS]+", args[0]):
        args = args[1:]
    script = args[0].strip("\"'") if args else ""
    return bool(INTAKE.fullmatch(script)) and FOLDER not in script.lower()


def only_reads(segment):
    index = program(segment)
    if index is None:
        return True
    prog = flat(segment[index])
    if FOLDER in prog.lower() or os.path.basename(prog) not in READERS:
        return False
    return not any(RUNS_PROGRAM.fullmatch(flat(word)) for word in segment)


def sharing_site(text):
    for match in HOST.finditer(text):
        host = (match.group(1) or match.group(2)).lower()
        if any(host == site or host.endswith("." + site) for site in SHARING_SITES):
            return host
    return None


def check_bash(cmd):
    names_folder = FOLDER in flat(cmd).lower()
    names_attachment = bool(ATTACHMENT.search(flat(cmd)))
    if names_folder or names_attachment:
        if HIDDEN_COMMAND.search(cmd):
            return HIDDEN_HINT
        try:
            parts = segments(cmd)
        except ValueError:
            return FOLDER_HINT if names_folder else INTAKE_HINT
        for segment in parts:
            if is_intake(segment):
                continue
            if ATTACHMENT.search(flat(" ".join(segment))):
                return INTAKE_HINT
            if names_folder and not only_reads(segment):
                return FOLDER_HINT
    if sharing_site(cmd) or sharing_site(flat(cmd)):
        return SHARING_HINT
    return None


def check(event):
    tool = event.get("tool_name", "")
    params = event.get("tool_input") or {}
    if tool == "Bash":
        return check_bash(params.get("command", ""))
    if tool == "WebFetch":
        url = params.get("url", "")
        if ATTACHMENT.search(url):
            return INTAKE_HINT
        if sharing_site(url):
            return SHARING_HINT
    return None


def main():
    try:
        reason = check(json.load(sys.stdin))
    except Exception as err:  # a broken hook must never block normal work
        print(f"guard-player-files: {err}", file=sys.stderr)
        return 0
    if reason:
        print(json.dumps({"hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        }}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
