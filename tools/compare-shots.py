#!/usr/bin/env python3
"""Compares a vanilla screenshot with a Paradox Text one, pixel by pixel.

    tools/compare-shots.py vanilla.png paradox.png [--out diff.png]

Take both shots of the same screen in one game session (or two runs with `enabled=false` and
`enabled=true` on a static screen). Prints the number of differing pixels and writes a diff image:
the vanilla shot dimmed, differing pixels in magenta. Exit status 1 when any pixel differs.

Needs numpy and Pillow.
"""
import argparse
import sys
from pathlib import Path

import numpy as np
from PIL import Image


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument('vanilla', type=Path)
    ap.add_argument('paradox', type=Path)
    ap.add_argument('--out', type=Path, help='diff image (default: <paradox>-diff.png)')
    a = ap.parse_args()
    v = np.asarray(Image.open(a.vanilla).convert('RGB')).astype(np.int16)
    p = np.asarray(Image.open(a.paradox).convert('RGB')).astype(np.int16)
    if p.shape != v.shape:
        print(f'size differs: vanilla {v.shape} paradox {p.shape}')
        return 1
    diff = np.abs(p - v).max(axis=2)
    n = int((diff > 0).sum())
    out = (v * 0.35).astype(np.uint8)
    out[diff > 0] = [255, 0, 255]
    name = a.out or a.paradox.with_name(a.paradox.stem + '-diff.png')
    Image.fromarray(out).save(name)
    if n:
        ys, xs = np.nonzero(diff)
        print(f'{n} of {diff.size} pixels differ (max channel delta {int(diff.max())}), '
              f'box x {xs.min()}..{xs.max()} y {ys.min()}..{ys.max()}; diff image {name}')
    else:
        print(f'identical: 0 of {diff.size} pixels differ; diff image {name}')
    return 1 if n else 0


if __name__ == '__main__':
    sys.exit(main())
