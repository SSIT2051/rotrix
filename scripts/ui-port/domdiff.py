#!/usr/bin/env python3
"""Compare the ported renderer's DOM with the original's, node by node.

    python3 scripts/ui-port/domdiff.py reference.html candidate.html
        [--skip SLOT] [--ignore ATTR[,ATTR]]

Prints the first differences in document order: tag, `data-slot` and class
attribute. `--skip` drops the subtrees rooted at a `data-slot`, which is how the
shared sidebar is left out when one route's panel is compared. Generated ids
and inline styles are ignored, and a label built from a timestamp is compared
by shape rather than by value, so what is compared is the structure, the
styling and the behaviour attributes that decide both, apart from values that
are formatted from live state (clocks, sizes, speeds).
"""

from __future__ import annotations

import sys
import re
from html.parser import HTMLParser
from pathlib import Path

VOID = {
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link",
    "meta", "source", "track", "wbr", "path", "rect", "circle", "line",
    "polyline", "polygon", "ellipse", "stop", "use",
}

# `aria-labelledby` and `aria-describedby` point at ids the library generates,
# so they cannot be compared; the rest of the accessibility surface can.
SKIP_ATTRS = {"id", "style", "srcset", "src", "aria-labelledby", "aria-describedby"}

# Attributes a caller drops for one route, for a difference it has understood
# and recorded; `--ignore` fills this in.
IGNORED_ATTRS: set[str] = set()


class Node:
    __slots__ = ("tag", "attrs", "children", "parent", "text")

    def __init__(self, tag, attrs, parent):
        self.tag = tag
        self.attrs = attrs
        self.children = []
        self.parent = parent
        self.text = ""


class Builder(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.root = Node("#document", {}, None)
        self.stack = [self.root]

    def handle_starttag(self, tag, attrs):
        node = Node(tag, {k: (v or "") for k, v in attrs}, self.stack[-1])
        self.stack[-1].children.append(node)
        if tag not in VOID:
            self.stack.append(node)

    def handle_startendtag(self, tag, attrs):
        node = Node(tag, {k: (v or "") for k, v in attrs}, self.stack[-1])
        self.stack[-1].children.append(node)

    def handle_data(self, data):
        if data.strip():
            self.stack[-1].text += data

    def handle_endtag(self, tag):
        for index in range(len(self.stack) - 1, 0, -1):
            if self.stack[index].tag == tag:
                del self.stack[index:]
                return


def load(path: Path) -> Node:
    """Parse a page, comparing what the renderer mounts rather than the frame.

    Both sides are full documents, but only the `#root` subtree is the
    renderer's output; the head, the boot script and the surrounding shell are
    the same on both sides and would only add noise.
    """
    builder = Builder()
    builder.feed(path.read_text())
    nodes: list[Node] = []
    flatten(builder.root, nodes)
    for node in nodes:
        if node.attrs.get("id") == "root":
            return node
    return builder.root


IGNORED = {"script", "style"}


SKIP_SLOTS: set[str] = set()


def flatten(node: Node, out: list[Node]) -> None:
    for child in node.children:
        if not isinstance(child, Node) or child.tag in IGNORED:
            continue
        if "hidden" in child.attrs:
            continue
        if child.attrs.get("data-slot") in SKIP_SLOTS:
            continue
        out.append(child)
        # Icon bodies are compared as whole elements; the original inlines the
        # same paths through React while the port renders them as inner HTML.
        if child.tag != "svg":
            flatten(child, out)


# Generated ids: the component library numbers its scroll areas and the task ids
# come from the store, so neither says anything about layout.
VOLATILE_DATA = {
    "data-base-ui-tooltip-trigger",
    "data-base-ui-inert",
    "data-id",
    "data-task-id",
}


# Attributes that decide behaviour rather than layout. `title` on a `<time>`
# is the wall clock that timestamp prints, which moves with the capture.
STATE_ATTRS = {
    "role",
    "disabled",
    "href",
    "aria-label",
    "aria-description",
    "aria-expanded",
    "aria-busy",
}

# Labels built from a timestamp move between the capture and the replay (the
# seeded rows are relative to the wall clock), so they are compared by shape
# only: the attribute has to be there, its value may differ.
CLOCK_VALUE = re.compile(
    r"\b\d{1,2}:\d{2}(:\d{2})?\s?[AP]M\b"
    r"|\b\d{4}-\d{2}-\d{2}T\d{2}:\d{2}"
    r"|\b(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec) \d{1,2}, \d{4}\b"
    r"|^(today|yesterday|tomorrow)(, .*)?$"
    r"|^\d+ (sec|min|hr)\.? ago$|^\d+ days? ago$"
)


# Sizes and speeds are formatted from live counters, so the dashboard's KPI
# tooltips and totals differ between a capture and a replay that started from
# different state. They are compared by shape only.
DATA_VALUE = re.compile(
    r"-?\d+(?:[.,]\d+)?\s?(?:[KMGTP]i?B|B)(?:/s)?"
)


def clock_valued(value: str) -> bool:
    return CLOCK_VALUE.search(value) is not None


def normalize(value: str) -> str:
    if clock_valued(value):
        return ""
    return DATA_VALUE.sub("#", value)


def signature(node: Node) -> tuple[str, str, str, str]:
    # Tailwind variants key off `data-*` and `role`, so they decide styling
    # exactly like the class list does.
    variants = " ".join(
        f"{key}={normalize(value)}"
        for key, value in sorted(node.attrs.items())
        if key not in IGNORED_ATTRS
        and (
            (key.startswith("data-") and key not in VOLATILE_DATA)
            or key in STATE_ATTRS
            or (key == "title" and node.tag != "time")
        )
    )
    return (
        node.tag,
        node.attrs.get("data-slot", ""),
        node.attrs.get("class", ""),
        variants,
    )


def path_of(node: Node) -> str:
    parts = []
    while node is not None and node.tag != "#document":
        slot = node.attrs.get("data-slot") or node.attrs.get("data-testid") or node.tag
        parts.append(slot)
        node = node.parent
    return " < ".join(reversed(parts[-8:]))


def main() -> int:
    paths = []
    skip_next = False
    ignore_next = False
    for value in sys.argv[1:]:
        if skip_next:
            SKIP_SLOTS.add(value)
            skip_next = False
        elif ignore_next:
            IGNORED_ATTRS.update(part for part in value.split(",") if part)
            ignore_next = False
        elif value == "--skip":
            skip_next = True
        elif value == "--ignore":
            ignore_next = True
        elif not value.startswith("--"):
            paths.append(value)
    if len(paths) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    reference, candidate = Path(paths[0]), Path(paths[1])
    ref_nodes: list[Node] = []
    cand_nodes: list[Node] = []
    flatten(load(reference), ref_nodes)
    flatten(load(candidate), cand_nodes)

    differences = 0
    for index in range(max(len(ref_nodes), len(cand_nodes))):
        if index >= len(ref_nodes):
            node = cand_nodes[index]
            print(f"+ extra   {path_of(node)} <{node.tag}> {node.attrs.get('class','')[:80]}")
            differences += 1
            continue
        if index >= len(cand_nodes):
            node = ref_nodes[index]
            print(f"- missing {path_of(node)} <{node.tag}> {node.attrs.get('class','')[:80]}")
            differences += 1
            continue
        want, got = signature(ref_nodes[index]), signature(cand_nodes[index])
        if want != got:
            differences += 1
            print(f"! at {path_of(ref_nodes[index])}")
            for label, a, b in (
                ("tag", want[0], got[0]),
                ("slot", want[1], got[1]),
                ("class", want[2], got[2]),
                ("attrs", want[3], got[3]),
            ):
                if a != b:
                    print(f"    {label} want: {a}")
                    print(f"    {label} got : {b}")
            if differences >= 25:
                print("... stopping after 25 differences")
                break

    print(f"nodes: reference={len(ref_nodes)} ported={len(cand_nodes)} differences={differences}")
    return 0 if differences == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
