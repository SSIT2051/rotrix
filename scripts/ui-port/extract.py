#!/usr/bin/env python3
"""Turn the reference DOM snapshots into Rust constants.

The fixtures in `fixtures/` are the DOM that Motrix's own renderer produces for
each route (captured with `capture.mjs` against a live rotrixd). Every class
string, icon body and static attribute in the ported UI comes from here, so the
markup cannot drift from the original by a typo.

    python3 scripts/ui-port/extract.py

writes `crates/rotrix-ui/src/motrix/classes.rs` and `icons.rs`.
"""

from __future__ import annotations

import re
import shutil
import subprocess
import sys
from html.parser import HTMLParser
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = Path(__file__).resolve().parent / "fixtures"
OUT = ROOT / "crates" / "rotrix-ui" / "src" / "motrix"

VOID = {
    "area", "base", "br", "col", "embed", "hr", "img", "input",
    "link", "meta", "source", "track", "wbr", "path", "rect", "circle",
    "line", "polyline", "polygon", "ellipse", "stop", "use",
}


class Node:
    __slots__ = ("tag", "attrs", "children", "parent")

    def __init__(self, tag: str, attrs: dict[str, str], parent: "Node | None"):
        self.tag = tag
        self.attrs = attrs
        self.children: list[Node | str] = []
        self.parent = parent

    def path(self) -> str:
        parts = []
        node: Node | None = self
        while node is not None and len(parts) < 4:
            slot = node.attrs.get("data-slot") or node.tag
            parts.append(slot)
            node = node.parent
        return " < ".join(parts)


class Builder(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=False)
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

    def handle_endtag(self, tag):
        for index in range(len(self.stack) - 1, 0, -1):
            if self.stack[index].tag == tag:
                del self.stack[index:]
                return

    def handle_data(self, data):
        self.stack[-1].children.append(data)


def walk(node: Node):
    for child in node.children:
        if isinstance(child, Node):
            yield child
            yield from walk(child)


def ident(name: str) -> str:
    name = re.sub(r"[^0-9A-Za-z]+", "_", name).strip("_").upper()
    if not name:
        name = "NODE"
    if name[0].isdigit():
        name = "N_" + name
    return name


def rust_str(value: str) -> str:
    escaped = value.replace("\\", "\\\\").replace('"', '\\"')
    return f'"{escaped}"'


def slot_of(node: Node) -> str:
    return node.attrs.get("data-slot") or node.tag


def ancestor_slot(node: Node) -> str:
    parent = node.parent
    while parent is not None:
        if parent.attrs.get("data-slot"):
            return parent.attrs["data-slot"]
        parent = parent.parent
    return ""


def collect():
    classes: dict[str, tuple[str, str]] = {}
    icons: dict[str, str] = {}
    fixtures = sorted(FIXTURES.glob("*.html"), key=lambda p: (p.name != "root.html", p.name))
    for fixture in fixtures:
        builder = Builder()
        builder.feed(fixture.read_text())
        for node in walk(builder.root):
            cls = node.attrs.get("class")
            if cls:
                base = ident(f"{ancestor_slot(node)}_{slot_of(node)}")
                key = base
                index = 2
                while key in classes and classes[key][0] != cls:
                    key = f"{base}__{index}"
                    index += 1
                classes.setdefault(key, (cls, node.path()))
            icon = node.attrs.get("data-icon")
            if icon and node.tag == "svg":
                body = inner_svg(node)
                if body:
                    icons.setdefault(ident("icon_" + icon), body)
    return classes, icons


def inner_svg(svg: Node) -> str:
    """Serialize an <svg>'s children, keeping the lucide path data intact."""
    out = []
    for child in svg.children:
        if isinstance(child, Node):
            attrs = " ".join(f'{k}="{v}"' for k, v in child.attrs.items())
            out.append(f"<{child.tag} {attrs}></{child.tag}>" if attrs else f"<{child.tag}></{child.tag}>")
        elif child.strip():
            out.append(child.strip())
    return "".join(out)


# Glyphs the captures never show because the state was not on screen when they
# were taken. Each is the other half of an icon the fixtures do contain, from
# the same Lucide set (`lucide-react@1.95`, the version Motrix pins).
EXTRA_ICONS = {
    "ICON_CHEVRON_UP": "<path d=\"m18 15-6-6-6 6\"></path>",
}


def tidy() -> None:
    """Format the generated files the way `cargo fmt` expects them."""
    rustfmt = shutil.which("rustfmt")
    if rustfmt is None:
        return
    for name in ("classes.rs", "icons.rs"):
        subprocess.run(
            [rustfmt, "--edition", "2024", str(OUT / name)],
            check=True,
            stdout=subprocess.DEVNULL,
        )


def write(classes, icons):
    OUT.mkdir(parents=True, exist_ok=True)
    lines = [
        "//! Class strings copied verbatim from Motrix's rendered DOM.",
        "//!",
        "//! Generated by `scripts/ui-port/extract.py` from the fixtures in",
        "//! `scripts/ui-port/fixtures`; do not edit by hand.",
        "",
    ]
    for key, (value, path) in classes.items():
        lines.append(f"/// `{path}`")
        lines.append(f"pub const {key}: &str = {rust_str(value)};")
    (OUT / "classes.rs").write_text("\n".join(lines) + "\n")

    lines = [
        "//! Lucide icon bodies copied from Motrix's rendered DOM.",
        "//!",
        "//! Generated by `scripts/ui-port/extract.py`; do not edit by hand.",
        "",
    ]
    for key, value in icons.items():
        lines.append(f"pub const {key}: &str = {rust_str(value)};")
    for key, value in EXTRA_ICONS.items():
        lines.append(f"pub const {key}: &str = {rust_str(value)};")
    (OUT / "icons.rs").write_text("\n".join(lines) + "\n")
    tidy()
    return len(classes), len(icons)


if __name__ == "__main__":
    classes, icons = collect()
    count_c, count_i = write(classes, icons)
    print(f"classes: {count_c}, icons: {count_i}", file=sys.stderr)
