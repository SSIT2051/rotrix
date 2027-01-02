#!/usr/bin/env python3
"""Write the task table the reference captures were taken with.

    python3 scripts/ui-port/seed.py /tmp/ui/rh

`capture.mjs` renders the original against a rotrixd that already had four
tasks (one failed, three finished), and the downloads capture shows them. The
same table has to exist for the port to render the same rows, so this writes
`tasks.json` into the data directory. Run it with the server stopped: rotrixd
saves its in-memory table on exit and would overwrite the file.
"""

from __future__ import annotations

import json
import sys
import time
from pathlib import Path

# Newest first: the list sorts by creation time, descending, as the capture
# shows (dead.iso on top).
# The engine prefixes its messages with the URI it was fetching, and the capture
# keeps that prefix in the row tooltip.
DEAD_URI = "http://127.0.0.1:29399/dead.iso"
TASKS = [
    ("dead.iso", "error", 0.0, False, f"{DEAD_URI}: error sending request for url ({DEAD_URI})", 3),
    ("medium.iso", "completed", 1.0, True, None, 4),
    ("big.iso", "completed", 1.0, True, None, 5),
    ("small.iso", "completed", 1.0, True, None, 12),
]


def task(index: int, name, status, progress, finished, error, age: int, now: int) -> dict:
    return {
        "id": f"0000000{index}-0000-4000-8000-00000000000{index}",
        "engineTaskId": f"seed-{index}",
        "name": name,
        "type": "http",
        "kind": "direct",
        "status": status,
        "progress": progress,
        "totalBytes": 0,
        "downloadedBytes": 0,
        "uploadedBytes": 0,
        "downloadSpeed": 0,
        "uploadSpeed": 0,
        "etaSeconds": 0,
        "connections": 0,
        "saveDir": "/tmp/rotrix-ui/downloads",
        "filename": name,
        "diskPath": f"/tmp/rotrix-ui/downloads/{name}",
        "createdAt": now - age * 1000,
        "updatedAt": now,
        "finishedAt": now if finished else None,
        "errorMessage": error,
        "uris": [f"http://127.0.0.1:29399/{name}"],
        "fileCount": 1,
        "infoHash": None,
        "pieceLength": 0,
        "priority": 0,
        "category": None,
        "dlLimit": 0,
        "ulLimit": 0,
        "files": [],
        "sizeWhenDone": 0,
    }


# Four notices, as the notification capture shows them: one a minute old, three
# two minutes old, all read and pointing at a task that still exists.
NOTIFICATIONS = [
    ("0000000n-0000-4000-8000-00000000000n", 65),
    ("0000000o-0000-4000-8000-00000000000o", 125),
    ("0000000p-0000-4000-8000-00000000000p", 125),
    ("0000000q-0000-4000-8000-00000000000q", 125),
]


def notification(index: int, item, now: int) -> dict:
    ident, age = item
    return {
        "id": ident,
        "kind": "info",
        "level": "info",
        "title": "",
        "body": "",
        "taskId": f"0000000{index}-0000-4000-8000-00000000000{index}",
        "createdAt": now - age * 1000,
        "read": True,
    }


def main() -> int:
    home = Path(sys.argv[1] if len(sys.argv) > 1 else "/tmp/ui/rh")
    home.mkdir(parents=True, exist_ok=True)
    now = int(time.time() * 1000)
    tasks = [
        task(index, *spec, now)
        for index, spec in enumerate(TASKS, start=1)
    ]
    (home / "tasks.json").write_text(json.dumps({"version": 1, "tasks": tasks}, indent=2))
    print(f"seeded {len(tasks)} tasks into {home / 'tasks.json'}")
    notices = [
        notification(index, item, now)
        for index, item in enumerate(NOTIFICATIONS, start=1)
    ]
    (home / "notifications.json").write_text(json.dumps(notices, indent=2))
    print(f"seeded {len(notices)} notifications into {home / 'notifications.json'}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
