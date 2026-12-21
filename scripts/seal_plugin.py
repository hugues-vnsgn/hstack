"""Reseal plugin/ after an edit: rewrite payload.json and the two hashes that pin it."""
import hashlib
import json
from pathlib import Path
import re
import stat
import sys

ROOT = Path(__file__).resolve().parents[1]
ANCHORS = {'adapters/runtime/payload.json', 'adapters/runtime/payload.py', 'adapters/host_tools.py'}
RUNTIME = ['__init__.py', 'json_input.py', 'activity.py', 'payload.py']
# Copied from the current manifest; only `files` and the two pinned hashes are recomputed.
COPIED = ['schema_version', 'revision', 'upstream_revision', 'legacy_paths']


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def encode(data):
    return json.dumps(data, indent=2, ensure_ascii=False) + '\n'


def substitute(path, pattern, replacement, flags=0):
    text, count = re.subn(pattern, replacement, path.read_text(encoding='utf-8'), flags=flags)
    if count != 1:
        raise ValueError('seal anchor not found once in ' + path.name)
    path.write_text(text, encoding='utf-8')


def seal(root=ROOT):
    if root.is_symlink() or not root.is_dir():
        raise ValueError('unsafe repository root')
    plugin = root.resolve() / 'plugin'
    if plugin.is_symlink() or not plugin.is_dir():
        raise ValueError('unsafe plugin root')
    for name in ANCHORS | {'adapters/runtime/' + filename for filename in RUNTIME}:
        if stat.S_IMODE((plugin / name).lstat().st_mode) != 0o644:
            raise ValueError('unsafe trust anchor/runtime mode: ' + name)
    files = []
    # Sort by the POSIX path string, as verify does: Path order puts `ketchup/` before `ketchup-video/`.
    for p in sorted(plugin.rglob('*'), key=lambda p: p.relative_to(plugin).as_posix()):
        name = p.relative_to(plugin).as_posix()
        if '__pycache__' in p.relative_to(plugin).parts:
            continue
        if p.is_symlink() or not (p.is_file() or p.is_dir()):
            raise ValueError('unsafe installed entry: ' + name)
        if p.is_file() and name not in ANCHORS:
            files.append({'path': name, 'sha256': digest(p),
                          'mode': '100' + format(stat.S_IMODE(p.stat().st_mode), '03o')})
    manifest = plugin / 'adapters/runtime/payload.json'
    current = json.loads(manifest.read_text(encoding='utf-8'))
    manifest.write_text(encode({key: current[key] for key in COPIED} | {'files': files}),
                        encoding='utf-8')
    substitute(plugin / 'adapters/runtime/payload.py', r"MANIFEST_SHA256 = '[^']+'",
               "MANIFEST_SHA256 = '" + digest(manifest) + "'")
    hashes = {filename: digest(plugin / 'adapters/runtime' / filename) for filename in RUNTIME}
    substitute(plugin / 'adapters/host_tools.py', r'RUNTIME_SHA256 = \{.*?\n\}',
               'RUNTIME_SHA256 = ' + json.dumps(hashes, indent=4), flags=re.S)


if __name__ == '__main__':
    try:
        seal()
    except (ValueError, OSError, KeyError) as exc:
        print('seal refused: ' + str(exc), file=sys.stderr)
        sys.exit(1)
