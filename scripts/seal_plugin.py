"""Reseal plugin/ after an edit: rewrite payload.json and the two hashes that pin it."""
import ast
import hashlib
import json
import re
import stat
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ANCHORS = {'adapters/runtime/payload.json', 'adapters/runtime/payload.py', 'adapters/host_tools.py'}
RUNTIME = ['__init__.py', 'json_input.py', 'activity.py', 'payload.py']
# Copied from the current manifest; only `files` and the two pinned hashes are recomputed.
COPIED = ['schema_version', 'revision', 'upstream_revision', 'legacy_paths']


def digest(path):
    return sha256(path.read_bytes())


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def encode(data):
    return json.dumps(data, indent=2, ensure_ascii=False) + '\n'


def substitute(path, pattern, replacement, flags=0):
    text, count = re.subn(pattern, replacement, path.read_text(encoding='utf-8'), flags=flags)
    if count != 1:
        raise ValueError('seal anchor not found once in ' + path.name)
    return text.encode('utf-8')


def verify_skips(payload):
    # Parsed, never imported, from the tree's own payload.py: the seal leaves out what verify does.
    body = ast.parse(payload.read_text(encoding='utf-8')).body
    values = {node.targets[0].id: node.value for node in body
              if isinstance(node, ast.Assign) and isinstance(node.targets[0], ast.Name)}
    try:
        marker = values['SESSION_MARKER']
        if ast.unparse(marker.func) != 're.compile' or len(marker.args) != 1 or marker.keywords:
            raise ValueError('SESSION_MARKER is not re.compile(<one literal>)')
        generated, host_metadata = (ast.literal_eval(values[key])
                                    for key in ('GENERATED_TREES', 'HOST_METADATA'))
        for skips in (generated, host_metadata):
            if not isinstance(skips, set) or not all(isinstance(s, str) for s in skips):
                raise ValueError('GENERATED_TREES and HOST_METADATA are not sets of strings')
        return generated, host_metadata, re.compile(ast.literal_eval(marker.args[0]))
    except (KeyError, AttributeError, IndexError, TypeError, ValueError, re.error) as exc:
        raise ValueError('payload.py skip lists are not the shape the seal reads') from exc


def seal(root=ROOT):
    if root.is_symlink() or not root.is_dir():
        raise ValueError('unsafe repository root')
    plugin = root.resolve() / 'plugin'
    if plugin.is_symlink() or not plugin.is_dir():
        raise ValueError('unsafe plugin root')
    for name in ANCHORS | {'adapters/runtime/' + filename for filename in RUNTIME}:
        if stat.S_IMODE((plugin / name).lstat().st_mode) != 0o644:
            raise ValueError('unsafe trust anchor/runtime mode: ' + name)
    generated, host_metadata, session_marker = verify_skips(plugin / 'adapters/runtime/payload.py')
    files = []
    # Sort by the POSIX path string, as verify does.
    # Path order puts `ketchup/` before `ketchup-video/`.
    for p in sorted(plugin.rglob('*'), key=lambda p: p.relative_to(plugin).as_posix()):
        name = p.relative_to(plugin).as_posix()
        # Verify never walks into a generated tree, and Bun's node_modules holds symlinks.
        if any(name.startswith(tree + '/') for tree in generated):
            continue
        # Verify refuses a symlink before it skips anything else, so the seal does too.
        if p.is_symlink() or not (p.is_file() or p.is_dir()):
            raise ValueError('unsafe installed entry: ' + name)
        if ('__pycache__' in p.relative_to(plugin).parts or p.name in host_metadata
                or name in generated or session_marker.fullmatch(name)):
            continue
        if p.is_file() and p.stat().st_mode & stat.S_IWOTH:
            raise ValueError('world-writable installed file: ' + name)
        if p.is_file() and name not in ANCHORS:
            files.append({'path': name, 'sha256': digest(p),
                          'mode': '100' + format(stat.S_IMODE(p.stat().st_mode), '03o')})
    manifest = plugin / 'adapters/runtime/payload.json'
    payload = plugin / 'adapters/runtime/payload.py'
    host_tools = plugin / 'adapters/host_tools.py'
    current = json.loads(manifest.read_text(encoding='utf-8'))
    # Every text is built before any is written, so a refused seal leaves the tree as it was.
    sealed = {key: current[key] for key in COPIED} | {'files': files}
    texts = {manifest: encode(sealed).encode('utf-8')}
    texts[payload] = substitute(payload, r"MANIFEST_SHA256 = '[^']+'",
                                "MANIFEST_SHA256 = '" + sha256(texts[manifest]) + "'")
    hashes = {filename: sha256(texts[payload]) if filename == 'payload.py'
              else digest(payload.parent / filename) for filename in RUNTIME}
    texts[host_tools] = substitute(host_tools, r'RUNTIME_SHA256 = \{.*?\n\}',
                                   'RUNTIME_SHA256 = ' + json.dumps(hashes, indent=4), flags=re.S)
    for path, text in texts.items():
        path.write_bytes(text)


if __name__ == '__main__':
    try:
        seal()
    except (ValueError, OSError, KeyError) as exc:
        print('seal refused: ' + str(exc), file=sys.stderr)
        sys.exit(1)
