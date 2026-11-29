#!/usr/bin/env python3
"""Extracts vanilla's fonts into a resource-pack directory for paradox-text tests and benchmarks.

The jar carries the font definitions and bitmap sheets; unifont lives in the asset index (it is
not in the jar, the game reads it from assets/objects). The result is what the game's resource
manager sees for fonts with no other pack enabled:

    tools/vanilla-font-pack.py OUT [--jar client.jar] [--assets ASSETS_DIR] [--index 32]

Then: PARADOX_TEST_VANILLA=OUT cargo test --release -p paradox-text
"""
import argparse
import json
import os
import zipfile
from pathlib import Path


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('out')
    ap.add_argument('--jar', default=os.path.expanduser('~/.gradle/caches/paradox-mc/26.2/client.jar'))
    ap.add_argument('--assets', default=None, help='directory with indexes/ and objects/')
    ap.add_argument('--index', default=None, help='asset index id (read from the version json when omitted)')
    a = ap.parse_args()
    out = Path(a.out) / 'assets'
    out.mkdir(parents=True, exist_ok=True)

    with zipfile.ZipFile(a.jar) as jar:
        for name in jar.namelist():
            if name.startswith(('assets/minecraft/font/', 'assets/minecraft/textures/font/')) and not name.endswith('/'):
                dst = out / name[len('assets/'):]
                dst.parent.mkdir(parents=True, exist_ok=True)
                dst.write_bytes(jar.read(name))

    index = a.index
    if index is None:
        version_json = Path(a.jar).with_name(Path(a.jar).parent.name + '.json')
        index = json.loads(version_json.read_text())['assetIndex']['id'] if version_json.exists() else '32'
    candidates = [a.assets] if a.assets else [
        os.path.expanduser('~/.local/share/ModrinthApp/meta/assets'),
        os.path.expanduser('~/.minecraft/assets'),
    ]
    for root in filter(None, candidates):
        idx = Path(root) / 'indexes' / f'{index}.json'
        if not idx.exists():
            continue
        objects = json.loads(idx.read_text())['objects']
        n = 0
        for key, obj in objects.items():
            if not key.startswith('minecraft/font/'):
                continue
            src = Path(root) / 'objects' / obj['hash'][:2] / obj['hash']
            if src.exists():
                dst = out / key
                dst.parent.mkdir(parents=True, exist_ok=True)
                dst.write_bytes(src.read_bytes())
                n += 1
        print(f'{n} font objects from {idx}')
        break
    else:
        print('asset index not found: unifont will be missing')
    print(f'vanilla font pack in {Path(a.out).resolve()}')


if __name__ == '__main__':
    main()
