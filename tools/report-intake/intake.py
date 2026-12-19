#!/usr/bin/env python3
"""Download a player's attachment and keep it only if it is safe to look at.

Usage:
  python3 -I ~/.claude/skills/report-intake/intake.py <folder-name> '<url>'...
  python3 -I ~/.claude/skills/report-intake/intake.py <folder-name> --file <path>...

The script downloads only files attached to a GitHub issue or a Discord message.
It keeps a file only if it is a kjk report zip, a kjk save, a picture, a video or a text file.
It refuses everything else and keeps nothing of it.
Kept files go to ~/kjk-player-files/<folder-name>/, and a report zip is also unpacked there.
"""
import hashlib
import io
import os
import re
import shutil
import stat
import sys
import urllib.request
import zipfile
from urllib.parse import unquote, urlsplit

ROOT = os.path.expanduser("~/kjk-player-files")
MAX_FILE = 60_000_000
MAX_UNPACKED = 300_000_000

ATTACHMENT = re.compile(
    r"https://(github\.com/(user-attachments/(files|assets)|kjk-engine/kjk/files)/"
    r"|(cdn\.discordapp\.com|media\.discordapp\.net)/attachments/).*"
)
# GitHub and Discord send an attachment's download on to these hosts.
FILE_HOSTS = {
    "github.com",
    "objects.githubusercontent.com",
    "private-user-images.githubusercontent.com",
    "github-production-user-asset-6210df.s3.amazonaws.com",
    "cdn.discordapp.com",
    "media.discordapp.net",
}
# The only files that kjk writes into a report zip.
REPORT_FILE = re.compile(
    r"[a-z0-9_-]{1,40}\.(txt|log|json)|flight-[0-9]{1,10}\.kjkf|now\.kjkv|screenshot\.png"
)
TEXT_EXTENSIONS = ("txt", "log", "json")


class Refused(Exception):
    pass


def kind_of(data, name):
    """Name the kind of a file from its first bytes, or refuse it."""
    head = data[:16]
    if head.startswith(b"\x89PNG\r\n\x1a\n"):
        return "png"
    if head.startswith(b"\xff\xd8\xff"):
        return "jpg"
    if head.startswith(b"GIF8"):
        return "gif"
    if head.startswith(b"RIFF") and head[8:12] == b"WEBP":
        return "webp"
    if head[4:8] == b"ftyp" and 8 <= int.from_bytes(head[:4], "big") <= 256:
        return "mp4"
    if head.startswith(b"\x1aE\xdf\xa3"):
        return "webm"
    if head.startswith(b"KJKV"):
        return "kjkv"
    if head.startswith(b"KJKF"):
        return "kjkf"
    if head.startswith(b"PK\x03\x04"):
        return "zip"
    extension = name.rsplit(".", 1)[1].lower() if "." in name else ""
    if extension in TEXT_EXTENSIONS:
        if b"\0" in data:
            raise Refused("it is named like a text file but is not plain text")
        return extension
    raise Refused("it is not a kjk report, a kjk save, a picture, a video or a text file")


def report_files(data):
    """Check that a zip is a kjk report and return its files as (name, bytes)."""
    try:
        archive = zipfile.ZipFile(io.BytesIO(data))
        entries = archive.infolist()
    except Exception:
        raise Refused("it is a broken zip")
    names = [entry.filename for entry in entries]
    if len(names) > 80 or len(set(names)) != len(names):
        raise Refused("it contains too many files or the same file twice")
    for entry in entries:
        if not REPORT_FILE.fullmatch(entry.filename):
            raise Refused(f"it contains {entry.filename!r}, and a kjk report never contains that file")
        if entry.flag_bits & 1:
            raise Refused("it is password-protected")
        if entry.compress_type not in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
            raise Refused("it uses a kind of compression that kjk never uses")
    if not {"note.txt", "system.txt"} <= set(names):
        raise Refused("it has no note.txt and system.txt, so it is not a kjk report")
    if sum(entry.file_size for entry in entries) > MAX_UNPACKED:
        raise Refused("it unpacks to more than 300 MB")
    files = []
    for entry in entries:
        try:
            with archive.open(entry) as source:
                body = source.read(entry.file_size + 1)
        except Exception:
            raise Refused(f"{entry.filename} inside it is broken")
        if len(body) != entry.file_size:
            raise Refused("its files are larger than the zip says")
        if kind_of(body, entry.filename) != entry.filename.rsplit(".", 1)[1]:
            raise Refused(f"{entry.filename} inside it is not what its name says")
        files.append((entry.filename, body))
    return files


def repack(files):
    """Build a new zip that contains only the checked files, so nothing hidden in the original comes along."""
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, body in files:
            archive.writestr(name, body)
    return out.getvalue()


def write(path, data):
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(fd, "wb") as out:
        out.write(data)


def keep(data, name, folder):
    kind = kind_of(data, name)
    files = report_files(data) if kind == "zip" else []
    stem = re.sub(r"[^A-Za-z0-9_-]", "_", name.rsplit(".", 1)[0])[:60] or "file"
    stem = f"{stem}-{hashlib.sha256(data).hexdigest()[:8]}"
    target = os.path.join(folder, f"{stem}.{kind}")
    unpacked = os.path.join(folder, stem)
    if os.path.exists(target):
        return f"{target} (already kept)"
    try:
        write(target, repack(files) if files else data)
        if files:
            os.mkdir(unpacked, 0o700)
            for file_name, body in files:
                write(os.path.join(unpacked, file_name), body)
    except BaseException:
        if os.path.lexists(target):
            os.remove(target)
        shutil.rmtree(unpacked, ignore_errors=True)
        raise
    return f"{target}, unpacked into {unpacked}/" if files else target


class OnlyFileHosts(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        parts = urlsplit(newurl)
        if parts.scheme != "https" or parts.hostname not in FILE_HOSTS or parts.port is not None:
            raise Refused(f"the link sends the download on to {parts.hostname}")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def download(url):
    parts = urlsplit(url)
    path = unquote(parts.path)
    if not ATTACHMENT.fullmatch(url) or parts.port is not None or "\\" in path or ".." in path.split("/"):
        raise Refused("only files attached to a GitHub issue or a Discord message are downloaded")
    opener = urllib.request.build_opener(OnlyFileHosts)
    request = urllib.request.Request(url, headers={"User-Agent": "kjk-report-intake"})
    try:
        with opener.open(request, timeout=60) as response:
            data = response.read(MAX_FILE + 1)
    except Refused:
        raise
    except Exception as err:
        raise Refused(f"the download failed ({err})")
    if len(data) > MAX_FILE:
        raise Refused("it is larger than 60 MB")
    return data


def read_local(path):
    try:
        if not stat.S_ISREG(os.stat(path).st_mode):
            raise Refused("it is not an ordinary file")
        with open(path, "rb") as source:
            data = source.read(MAX_FILE + 1)
    except OSError as err:
        raise Refused(f"it could not be read ({err.strerror})")
    if len(data) > MAX_FILE:
        raise Refused("it is larger than 60 MB")
    return data


def main(argv):
    if len(argv) < 2 or argv[1:] == ["--file"]:
        print(__doc__)
        return 2
    label, items = argv[0], argv[1:]
    if not re.fullmatch(r"[A-Za-z0-9_-]{1,60}", label):
        print("The folder name may contain only letters, digits, - and _.")
        return 2
    local = items[0] == "--file"
    if local:
        items = items[1:]
    folder = os.path.join(ROOT, label)
    os.makedirs(folder, mode=0o700, exist_ok=True)
    failed = False
    for item in items:
        name = item
        try:
            name = os.path.basename(item if local else unquote(urlsplit(item).path)) or "file"
            data = read_local(item) if local else download(item)
            print(f"OK {name} -> {keep(data, name, folder)}")
        except Exception as why:
            failed = True
            print(f"REFUSED {name}: {why}. Nothing was kept. Tell the owner, and do not fetch it in another way.")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
