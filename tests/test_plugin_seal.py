import json
import shutil
import stat
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
SEAL = ROOT / "scripts" / "seal_plugin.py"
MARKETPLACES = [".claude-plugin/marketplace.json", ".cursor-plugin/marketplace.json"]


def _git(*args: str) -> bytes:
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, check=True).stdout


def _tracked() -> list[str]:
    return [n for n in _git("ls-files", "-z", "--", "plugin").decode().split("\0") if n]


def _export(dest: Path) -> Path:
    # Tracked files as they stand in the working tree, so a stale seal fails before commit too.
    # ls-files only reads the index; nothing is written to the repository.
    for name in _tracked():
        source = ROOT / name
        if not source.exists():
            continue
        target = dest / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(source.read_bytes())
        target.chmod(0o755 if source.stat().st_mode & stat.S_IXUSR else 0o644)
    (dest / "scripts").mkdir()
    shutil.copy(SEAL, dest / "scripts" / SEAL.name)
    return dest


def _run(script: Path, *args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, "-I", "-B", str(script), *args], capture_output=True, text=True
    )


def _seal(root: Path) -> subprocess.CompletedProcess[str]:
    return _run(root / "scripts" / SEAL.name)


def _verify(root: Path) -> int:
    return _run(root / "plugin" / "adapters" / "host_tools.py", "bind").returncode


def _flip_first_byte(path: Path) -> None:
    body = bytearray(path.read_bytes())
    body[0] ^= 0x01
    path.write_bytes(bytes(body))


def _snapshot(root: Path) -> dict[str, tuple[bytes, int]]:
    return {
        p.relative_to(root).as_posix(): (p.read_bytes(), p.stat().st_mode)
        for p in sorted((root / "plugin").rglob("*"))
        if p.is_file()
    }


def test_sealing_the_tree_changes_nothing(tmp_path: Path) -> None:
    root = _export(tmp_path)
    before = _snapshot(root)
    assert _seal(root).returncode == 0
    assert _snapshot(root) == before, (
        "stale seal: git add new plugin/ files, then run python3 -I -B scripts/seal_plugin.py"
    )
    assert _verify(root) == 0


def test_a_one_byte_edit_fails_verify_until_resealed(tmp_path: Path) -> None:
    root = _export(tmp_path)
    assert _verify(root) == 0
    _flip_first_byte(root / "plugin" / "README.md")
    assert _verify(root) == 2
    assert _seal(root).returncode == 0
    assert _verify(root) == 0


# Files verify's inventory leaves out, so the seal must leave them out of payload.json too.
@pytest.mark.parametrize(
    "stray",
    [
        "adapters/.DS_Store",
        "skills/hugues-mode/scripts/node_modules/left-pad/index.js",
        ".in_use/4242",
        ".orphaned_at",
    ],
)
def test_files_verify_skips_stay_out_of_the_seal(tmp_path: Path, stray: str) -> None:
    root = _export(tmp_path)
    manifest = root / "plugin" / "adapters" / "runtime" / "payload.json"
    before = manifest.read_bytes()
    extra = root / "plugin" / stray
    extra.parent.mkdir(parents=True, exist_ok=True)
    extra.write_bytes(b"x")
    assert _seal(root).returncode == 0
    assert manifest.read_bytes() == before
    assert _verify(root) == 0


# A skip list the seal cannot read the way verify does must stop the seal, not reshape payload.json.
@pytest.mark.parametrize(
    ("current", "reshaped"),
    [
        ("SESSION_MARKER = re.compile(", "SESSION_MARKER = re.escape("),
        (
            "GENERATED_TREES = {'skills/hugues-mode/scripts/node_modules'}",
            "GENERATED_TREES = 'skills/hugues-mode/scripts/node_modules'",
        ),
        ("HOST_METADATA = {'.DS_Store'}", "HOST_METADATA = '.DS_Store'"),
        ("HOST_METADATA = {'.DS_Store'}", "HOST_METADATA = {0}"),
    ],
)
def test_seal_refuses_a_reshaped_skip_list(tmp_path: Path, current: str, reshaped: str) -> None:
    root = _export(tmp_path)
    payload = root / "plugin" / "adapters" / "runtime" / "payload.py"
    text = payload.read_text(encoding="utf-8")
    assert text.count(current) == 1
    payload.write_text(text.replace(current, reshaped), encoding="utf-8")
    result = _seal(root)
    assert result.returncode == 1
    assert result.stderr.startswith("seal refused")


def test_seal_refuses_a_symlinked_host_metadata_file(tmp_path: Path) -> None:
    root = _export(tmp_path)
    (root / "plugin" / "adapters" / ".DS_Store").symlink_to("../README.md")
    assert _verify(root) == 2
    result = _seal(root)
    assert result.returncode == 1
    assert result.stderr.startswith("seal refused")


def test_seal_refuses_a_world_writable_file(tmp_path: Path) -> None:
    root = _export(tmp_path)
    (root / "plugin" / "README.md").chmod(0o666)
    result = _seal(root)
    assert result.returncode == 1
    assert "world-writable" in result.stderr


def test_a_refused_seal_writes_nothing(tmp_path: Path) -> None:
    root = _export(tmp_path)
    _flip_first_byte(root / "plugin" / "README.md")
    host_tools = root / "plugin" / "adapters" / "host_tools.py"
    host_tools.write_text(
        host_tools.read_text(encoding="utf-8").replace("RUNTIME_SHA256 = {", "RUNTIME = {"),
        encoding="utf-8",
    )
    before = _snapshot(root)
    assert _seal(root).returncode == 1
    assert _snapshot(root) == before


def test_plugin_tree_has_no_symlinks() -> None:
    names = _tracked()
    assert len(names) > 0
    assert [n for n in names if (ROOT / n).is_symlink()] == []


@pytest.mark.parametrize("marketplace", MARKETPLACES)
def test_marketplace_source_resolves_to_plugin(marketplace: str) -> None:
    manifest = ROOT / marketplace
    plugins = json.loads(manifest.read_text(encoding="utf-8"))["plugins"]
    assert len(plugins) > 0
    for plugin in plugins:
        assert (ROOT / plugin["source"]).resolve() == ROOT / "plugin"
