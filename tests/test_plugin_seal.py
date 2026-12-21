import io
import json
import shutil
import subprocess
import sys
import tarfile
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
SEAL = ROOT / "scripts" / "seal_plugin.py"
MARKETPLACES = [".claude-plugin/marketplace.json", ".cursor-plugin/marketplace.json"]


def _git(*args: str) -> bytes:
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, check=True).stdout


def _tree() -> str:
    # The tracked working tree, so a stale seal fails before commit too; a clean tree is HEAD.
    return _git("stash", "create").decode().strip() or "HEAD"


def _export(dest: Path) -> Path:
    archive = _git("-c", "tar.umask=0022", "archive", "--format=tar", _tree(), "plugin")
    with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
        tar.extractall(dest, filter="data")
    (dest / "scripts").mkdir()
    shutil.copy(SEAL, dest / "scripts" / SEAL.name)
    return dest


def _run(script: Path, *args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, "-I", "-B", str(script), *args], capture_output=True, text=True
    )


def _seal(root: Path) -> None:
    result = _run(root / "scripts" / SEAL.name)
    assert result.returncode == 0, result.stderr


def _verify(root: Path) -> int:
    return _run(root / "plugin" / "adapters" / "host_tools.py", "bind").returncode


def _snapshot(root: Path) -> dict[str, tuple[bytes, int]]:
    return {
        p.relative_to(root).as_posix(): (p.read_bytes(), p.stat().st_mode)
        for p in sorted((root / "plugin").rglob("*"))
        if p.is_file()
    }


def test_sealing_the_tree_changes_nothing(tmp_path: Path) -> None:
    root = _export(tmp_path)
    before = _snapshot(root)
    _seal(root)
    assert _snapshot(root) == before
    assert _verify(root) == 0


def test_a_one_byte_edit_fails_verify_until_resealed(tmp_path: Path) -> None:
    root = _export(tmp_path)
    edited = root / "plugin" / "README.md"
    body = bytearray(edited.read_bytes())
    body[0] ^= 0x01
    edited.write_bytes(bytes(body))
    assert _verify(root) == 2
    _seal(root)
    assert _verify(root) == 0


def test_plugin_tree_has_no_symlinks() -> None:
    rows = _git("ls-tree", "-r", _tree(), "--", "plugin").decode().splitlines()
    assert len(rows) > 0
    assert [row for row in rows if row.startswith("120000 ")] == []


@pytest.mark.parametrize("marketplace", MARKETPLACES)
def test_marketplace_source_resolves_to_plugin(marketplace: str) -> None:
    manifest = ROOT / marketplace
    plugins = json.loads(manifest.read_text(encoding="utf-8"))["plugins"]
    assert len(plugins) > 0
    for plugin in plugins:
        assert (ROOT / plugin["source"]).resolve() == ROOT / "plugin"
