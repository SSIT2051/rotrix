#!/usr/bin/env python3
"""Print a captured route as an indented tree.

    python3 scripts/ui-port/tree.py scripts/ui-port/fixtures/settings.html
    python3 scripts/ui-port/tree.py scripts/ui-port/fixtures/settings.html --skip sidebar-wrapper

Class lists are long and mostly repeated; `--classes` keeps them, the default
only shows the slots and testids that identify a node.
"""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))

from domdiff import Node, flatten, load  # noqa: E402

SHOWN = ("data-slot", "data-testid", "data-sidebar", "data-variant", "data-size", "data-state", "role")


def render(node: Node, depth: int, with_classes: bool, out: list[str], skip: str | None = None) -> None:
    if skip and node.attrs.get("data-slot") == skip and node.attrs.get("data-slot") not in {"sidebar"}:
        out.append("  " * depth + f"[{skip} subtree skipped]")
        return
    parts = [node.tag]
    for key in SHOWN:
        if key in node.attrs:
            parts.append(f'{key.removeprefix("data-")}={node.attrs[key]}')
    if node.attrs.get("id"):
        parts.append(f'#{node.attrs["id"]}')
    text = node.text.strip().replace("\n", " ")
    if text:
        parts.append(f'"{text[:40]}"')
    out.append("  " * depth + " ".join(parts))
    if with_classes and node.attrs.get("class"):
        out.append("  " * depth + f"  .{node.attrs['class']}")
    for child in node.children:
        render(child, depth + 1, with_classes, out, skip)


def main() -> int:
    paths = [value for value in sys.argv[1:] if not value.startswith("--")]
    with_classes = "--classes" in sys.argv
    skip = None
    if "--skip" in sys.argv:
        skip = sys.argv[sys.argv.index("--skip") + 1]
        paths = [value for value in paths if value != skip]

    for path in paths:
        root = load(Path(path))
        out: list[str] = []
        for child in root.children:
            render(child, 0, with_classes, out, skip)
        print("\n".join(out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
