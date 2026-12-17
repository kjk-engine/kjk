"""Runs Meshy's Multi-Image to 3D through its API and downloads every result (step 2.1).

The script sends up to 4 views of a character to Meshy, waits for the model,
and downloads each model file and texture before Meshy deletes them. Meshy
keeps the results of API tasks for only 3 days.

- The API key is read from a file, so it never appears on a command line or
  in the output. Only requests to api.meshy.ai carry the key. The downloads
  use the signed links that Meshy returns, without the key.
- The views go to Meshy in the order given, with the front view first.
- Each run gets its own folder with the request settings (without the
  pictures), the final task record, the model files and the textures.

Usage:
    python meshy_run.py balance --key-file KEY
    python meshy_run.py run --key-file KEY --name body-75-1 --out FOLDER \
        --views front.png left.png back.png right.png [--model meshy-7.5] [--geometry 4k]
    python meshy_run.py fetch --key-file KEY --task TASK_ID --name body-75-1 --out FOLDER
"""

from __future__ import annotations

import argparse
import base64
import json
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

API = "https://api.meshy.ai/openapi/v2"


def read_key(path: str) -> str:
    key = Path(path).read_text(encoding="utf-8").strip()
    if not key:
        raise SystemExit("the key file is empty")
    return key


def call(key: str, method: str, url: str, body: dict | None = None) -> tuple[dict, dict]:
    if not url.startswith(API):
        raise ValueError("the key is only sent to Meshy's API")
    data = json.dumps(body).encode("utf-8") if body is not None else None
    request = urllib.request.Request(url, data=data, method=method)
    request.add_header("Authorization", f"Bearer {key}")
    if data is not None:
        request.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(request, timeout=300) as response:
            return json.loads(response.read().decode("utf-8")), dict(response.headers)
    except urllib.error.HTTPError as error:
        text = error.read().decode("utf-8", "replace")
        raise SystemExit(f"Meshy answered {error.code} to {method} {url}: {text}") from None


def data_uri(path: Path) -> str:
    kind = {".png": "png", ".jpg": "jpeg", ".jpeg": "jpeg", ".webp": "webp"}[path.suffix.lower()]
    return f"data:image/{kind};base64," + base64.b64encode(path.read_bytes()).decode("ascii")


def request_body(args: argparse.Namespace) -> dict:
    body = {
        "ai_model": args.model,
        "geometry_resolution": args.geometry,
        "should_texture": not args.no_texture,
        "image_enhancement": False,
        "should_remesh": False,
        "target_formats": ["glb", "obj", "fbx"],
        "multi_view_thumbnails": True,
        "thumbnail_resolution": 1024,
    }
    if not args.no_texture:
        body["texture_model"] = "meshy-7"
        body["enable_pbr"] = True
        body["texture_resolution"] = args.texture
    # No pose_mode: leaving it out keeps the pose of the pictures.
    return body


def download(url: str, target: Path) -> int:
    with urllib.request.urlopen(url, timeout=600) as response:
        data = response.read()
    target.write_bytes(data)
    return len(data)


def url_name(url: str, fallback: str) -> str:
    name = Path(urllib.parse.urlparse(url).path).name
    return name or fallback


def wait_and_fetch(key: str, task_id: str, folder: Path) -> dict:
    url = f"{API}/tasks/{task_id}"
    last = None
    while True:
        task, headers = call(key, "GET", url)
        status, progress = task.get("status"), task.get("progress")
        if (status, progress) != last:
            print(f"[meshy] {task_id}: {status} {progress}%", flush=True)
            last = (status, progress)
        if status in ("SUCCEEDED", "FAILED", "CANCELED"):
            break
        try:
            delay = float(headers.get("Retry-After", 5))
        except ValueError:
            delay = 5.0
        time.sleep(min(max(delay, 5.0), 30.0))
    (folder / "task.json").write_text(json.dumps(task, indent=2), encoding="utf-8")
    if status != "SUCCEEDED":
        print(f"[meshy] the task ended as {status}: {json.dumps(task.get('task_error'))}")
        return task
    output = task.get("output") or {}
    saved = {}
    for fmt, link in (output.get("model_urls") or {}).items():
        if link:
            name = url_name(link, f"model.{fmt}")
            saved[name] = download(link, folder / name)
    for index, textures in enumerate(output.get("texture_urls") or []):
        for kind, link in textures.items():
            if link:
                name = url_name(link, f"texture_{index}_{kind}.png")
                if name in saved:
                    name = f"{index}_{kind}_{name}"
                saved[name] = download(link, folder / name)
    thumbs = folder / "thumbnails"
    thumbs.mkdir(exist_ok=True)
    if output.get("thumbnail_url"):
        download(output["thumbnail_url"], thumbs / "thumbnail.png")
    for side, link in (output.get("thumbnail_urls") or {}).items():
        if link:
            download(link, thumbs / f"{side}.png")
    for name, size in sorted(saved.items()):
        print(f"[meshy] saved {name} ({size / 1e6:.1f} MB)")
    print(f"[meshy] faces {output.get('face_count')}, credits used {task.get('consumed_credits')}")
    return task


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    balance = sub.add_parser("balance")
    balance.add_argument("--key-file", required=True)
    run = sub.add_parser("run")
    run.add_argument("--key-file", required=True)
    run.add_argument("--name", required=True)
    run.add_argument("--out", required=True)
    run.add_argument("--views", nargs="+", required=True, help="front view first, at most 4 pictures")
    run.add_argument("--model", default="meshy-7.5")
    run.add_argument("--geometry", default="4k", choices=["standard", "2k", "4k"])
    run.add_argument("--texture", default="4k", choices=["2k", "4k", "8k"])
    run.add_argument(
        "--no-texture",
        action="store_true",
        help="skip Meshy PBR texturing (useful for bald head shape-only sculpts)",
    )
    fetch = sub.add_parser("fetch")
    fetch.add_argument("--key-file", required=True)
    fetch.add_argument("--task", required=True)
    fetch.add_argument("--name", required=True)
    fetch.add_argument("--out", required=True)
    args = parser.parse_args()
    key = read_key(args.key_file)

    if args.command == "balance":
        answer, _ = call(key, "GET", f"{API}/balance")
        print(json.dumps(answer))
        return 0

    folder = Path(args.out) / args.name
    folder.mkdir(parents=True, exist_ok=True)
    if args.command == "fetch":
        wait_and_fetch(key, args.task, folder)
        return 0

    views = [Path(v) for v in args.views]
    if not 1 <= len(views) <= 4:
        raise SystemExit("Meshy takes 1 to 4 views")
    body = request_body(args)
    record = dict(body, views=[str(v) for v in views])
    (folder / "request.json").write_text(json.dumps(record, indent=2), encoding="utf-8")
    body["image_urls"] = [data_uri(v) for v in views]
    task, _ = call(key, "POST", f"{API}/multi-image-to-3d", body)
    task_id = task.get("id")
    (folder / "task-id.txt").write_text(f"{task_id}\n", encoding="utf-8")
    print(f"[meshy] created task {task_id} for {args.name}", flush=True)
    wait_and_fetch(key, task_id, folder)
    return 0


if __name__ == "__main__":
    sys.exit(main())
