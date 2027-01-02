#!/usr/bin/env python3
"""Copy the images the original inlines into its markup out of a capture.

Vite inlines small images as `data:image/webp;base64,...` and keeps file URLs
in `srcset` for the 2x copy, so a capture carries the 1x bytes and names the 2x
file. This decodes each 1x blob to `<out>/<name>@1x.webp` and copies the 2x files
from the original's build, which is what the ported renderer serves instead of a
data URI.

    python3 scripts/ui-port/assets.py scripts/ui-port/fixtures/*.html \
        --build /tmp/motrix/dist/renderer-web/assets \
        --out crates/rotrix-ui/assets/motrix
"""

from __future__ import annotations

import argparse
import base64
import re
import shutil
from pathlib import Path

IMG = re.compile(r"<img\b[^>]*>")
DATA_URI = re.compile(r'src="data:image/(webp|png);base64,([A-Za-z0-9+/=]+)"')
TWICE = re.compile(r"/assets/([^/\"\s@]+)@2x-[^\"\s]*\.(webp|png)")
HASHED = re.compile(r"@2x-[0-9A-Za-z_-]{8}\.webp$")


def images(html: str):
    """Yield (name, format, 1x bytes) for every inlined image, named by its srcset."""
    for tag in IMG.findall(html):
        data = DATA_URI.search(tag)
        twice = TWICE.search(tag)
        if not (data and twice):
            continue
        yield twice.group(1), data.group(1), base64.b64decode(data.group(2))


def extract(fixtures: list[Path], out: Path, build: Path | None) -> int:
    out.mkdir(parents=True, exist_ok=True)
    written = 0
    for fixture in fixtures:
        for name, fmt, blob in images(fixture.read_text()):
            target = out / f"{name}@1x.{fmt}"
            if not target.exists():
                target.write_bytes(blob)
                written += 1
    if build:
        for source in sorted(build.glob("*@2x*.webp")):
            if HASHED.search(source.name):
                target = out / HASHED.sub("@2x.webp", source.name)
                if not target.exists():
                    shutil.copy2(source, target)
                    written += 1
    return written


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("fixtures", nargs="+", type=Path)
    parser.add_argument("--build", type=Path, help="the original's built assets folder")
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    print(f"{extract(args.fixtures, args.out, args.build)} files written to {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
