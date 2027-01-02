#!/usr/bin/env python3
"""Compare two renderer screenshots.

    python3 scripts/ui-port/compare.py reference.png candidate.png

Reports the mean channel difference and how many pixels differ noticeably.
Animations must be frozen when capturing, otherwise the engine status dot's
pulse ring alone exceeds the threshold.
"""

from __future__ import annotations

import sys
from pathlib import Path

PIXEL_THRESHOLD = 8
PIXEL_BUDGET = 100
MEAN_BUDGET = 0.05


def main() -> int:
    if len(sys.argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    try:
        from PIL import Image
        import numpy as np
    except ImportError:
        print("needs pillow and numpy: pip install pillow numpy", file=sys.stderr)
        return 2

    reference = np.asarray(Image.open(Path(sys.argv[1])).convert("RGB")).astype(int)
    candidate = np.asarray(Image.open(Path(sys.argv[2])).convert("RGB")).astype(int)
    if reference.shape != candidate.shape:
        print(f"size mismatch: {reference.shape} vs {candidate.shape}")
        return 1

    difference = np.abs(reference - candidate).max(axis=2)
    mean = difference.mean()
    pixels = int((difference > PIXEL_THRESHOLD).sum())
    print(f"mean {mean:.4f}  pixels>{PIXEL_THRESHOLD} {pixels}")
    if pixels:
        rows, columns = np.nonzero(difference > PIXEL_THRESHOLD)
        print(f"bbox x {columns.min()}..{columns.max()} y {rows.min()}..{rows.max()}")
    ok = mean <= MEAN_BUDGET and pixels <= PIXEL_BUDGET
    print("PASS" if ok else "FAIL")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
