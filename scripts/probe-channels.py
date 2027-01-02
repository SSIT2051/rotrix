#!/usr/bin/env python3
"""Ask a running rotrixd about every channel in the catalogue and report gaps.

Usage: scripts/probe-channels.py [--port 29141] [--binary target/debug/rotrixd]

Each channel is called with `{}` and the response is classified:

  ok          - handled and returned a value
  invalid     - handled, rejected the empty arguments (400/409/422)
  notPorted   - known to Motrix but still unimplemented in Rotrix
  unknown     - not in the catalogue (a dispatch bug)

Exit status is 0 only when nothing is notPorted or unknown.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PROTOCOL = ROOT / "crates" / "rotrix-core" / "src" / "protocol.rs"


def catalogue(name: str) -> list[str]:
    body = PROTOCOL.read_text()
    match = re.search(rf"pub const {name}: \[&str; \d+\] = \[(.*?)\n\];", body, re.S)
    if not match:
        raise SystemExit(f"probe: can not find {name} in {PROTOCOL}")
    return re.findall(r'"([^"]+)"', match.group(1))


def call(port: int, channel: str, payload: dict) -> tuple[int, dict]:
    kind, _ = channel.split(":", 1)
    url = f"http://127.0.0.1:{port}/rpc/{kind}/{channel}"
    request = urllib.request.Request(
        url,
        data=json.dumps(payload).encode(),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    try:
        with urllib.request.urlopen(request, timeout=20) as response:
            return response.status, json.loads(response.read() or b"{}")
    except urllib.error.HTTPError as error:
        raw = error.read()
        try:
            return error.code, json.loads(raw or b"{}")
        except json.JSONDecodeError:
            return error.code, {"raw": raw.decode(errors="replace")}
    except Exception as error:  # noqa: BLE001 - probe keeps going
        return 0, {"raw": str(error)}


def classify(status: int, body: dict) -> str:
    error = body.get("error") if isinstance(body, dict) else None
    code = error.get("code") if isinstance(error, dict) else None
    if code == "notPorted":
        return "notPorted"
    if code == "unknownChannel":
        return "unknown"
    if status == 200:
        return "ok"
    if status in (400, 409, 422):
        return "invalid"
    return "error"


def wait_ready(port: int, process: subprocess.Popen) -> None:
    for _ in range(120):
        if process.poll() is not None:
            raise SystemExit("probe: rotrixd exited before it was ready")
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/healthz", timeout=2):
                return
        except Exception:  # noqa: BLE001 - not up yet
            time.sleep(0.25)
    raise SystemExit("probe: rotrixd did not become ready")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, default=29141)
    parser.add_argument("--binary", default=str(ROOT / "target" / "debug" / "rotrixd"))
    parser.add_argument("--verbose", action="store_true")
    args = parser.parse_args()

    home = Path(tempfile.mkdtemp(prefix="rotrix-probe-"))
    env = dict(os.environ, ROTRIX_HOME=str(home))
    process = subprocess.Popen(
        [args.binary, "--host", "127.0.0.1", "--port", str(args.port)],
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        wait_ready(args.port, process)
        buckets: dict[str, list[str]] = {}
        for channel in catalogue("COMMANDS") + catalogue("QUERIES"):
            status, body = call(args.port, channel, {})
            bucket = classify(status, body)
            buckets.setdefault(bucket, []).append(channel)
            if args.verbose and bucket not in ("ok", "invalid"):
                print(f"  {bucket}: {channel} -> {status} {json.dumps(body)[:160]}")
        total = sum(len(items) for items in buckets.values())
        gaps = len(buckets.get("notPorted", [])) + len(buckets.get("unknown", []))
        print(
            f"channels: {total} probed, "
            f"{len(buckets.get('notPorted', []))} notPorted, "
            f"{len(buckets.get('unknown', []))} unknown, "
            f"{len(buckets.get('ok', []))} ok, "
            f"{len(buckets.get('invalid', []))} invalid, "
            f"{len(buckets.get('error', []))} error"
        )
        for bucket in ("notPorted", "unknown", "error"):
            for channel in buckets.get(bucket, []):
                print(f"  {bucket}: {channel}")
        return 1 if gaps or buckets.get("error") else 0
    finally:
        process.terminate()
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()
        shutil.rmtree(home, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
