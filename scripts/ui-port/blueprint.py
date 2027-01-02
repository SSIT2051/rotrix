#!/usr/bin/env python3
"""Print a capture's tree with the constant name `extract.py` gave each node.

    python3 scripts/ui-port/blueprint.py downloads [--depth 8] [--from 3]

`extract.py` names a class constant after its nearest `data-slot` ancestor and
its own slot, then numbers collisions in document order, so a node's name can
only be resolved by replaying that pass. This does exactly that, which makes it
the map to write a route against: every line names the constant to use.
"""

from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import extract as e  # noqa: E402


def assign_keys(fixtures):
    """Replay `extract.collect()` while remembering which node owns each key."""
    classes: dict[str, tuple[str, str]] = {}
    owners: dict[int, str] = {}
    builders: dict[str, e.Builder] = {}
    for fixture in fixtures:
        builder = e.Builder()
        builder.feed(fixture.read_text())
        builders[fixture.stem] = builder
        for node in e.walk(builder.root):
            cls = node.attrs.get("class")
            if not cls:
                continue
            base = e.ident(f"{e.ancestor_slot(node)}_{e.slot_of(node)}")
            key, index = base, 2
            while key in classes and classes[key][0] != cls:
                key = f"{base}__{index}"
                index += 1
            classes.setdefault(key, (cls, node.path()))
            owners.setdefault(id(node), key)
    return owners, builders


def main() -> int:
    name = sys.argv[1] if len(sys.argv) > 1 else "root"
    depth_limit = 99
    skip = 0
    args = sys.argv[2:]
    while args:
        flag = args.pop(0)
        if flag == "--depth":
            depth_limit = int(args.pop(0))
        elif flag == "--from":
            skip = int(args.pop(0))
    fixtures = sorted(
        (Path(__file__).resolve().parent / "fixtures").glob("*.html"),
        key=lambda p: (p.name != "root.html", p.name),
    )
    owners, builders = assign_keys(fixtures)
    builder = builders[name]

    def walk(node, depth=0):
        for child in node.children:
            if not isinstance(child, e.Node) or "hidden" in child.attrs:
                continue
            if depth >= skip:
                if depth - skip > depth_limit:
                    continue
                key = owners.get(id(child), "")
                attrs = {
                    k: v
                    for k, v in child.attrs.items()
                    if k not in ("class", "style") and not v.startswith("base-ui")
                }
                print(
                    "  " * (depth - skip)
                    + f"{child.tag} {key} {attrs if attrs else ''}".rstrip()
                )
            walk(child, depth + 1)

    walk(builder.root)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
