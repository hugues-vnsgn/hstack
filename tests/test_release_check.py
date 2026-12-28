import json
import subprocess
from collections.abc import Callable
from pathlib import Path
from typing import Any

import pytest

from scripts.release_check import Failure, check, main, release, tags_on_origin

ROOT = Path(__file__).resolve().parent.parent

PLUGIN_FIELDS: list[tuple[str, tuple[str | int, ...]]] = [
    (".claude-plugin/marketplace.json", ("metadata", "version")),
    (".claude-plugin/marketplace.json", ("plugins", 0, "version")),
    (".cursor-plugin/marketplace.json", ("metadata", "version")),
    ("plugin/.claude-plugin/plugin.json", ("version",)),
    ("plugin/.cursor-plugin/plugin.json", ("version",)),
    ("plugin/.antigravity-plugin/plugin.json", ("version",)),
]
LOCK_PACKAGES = ("hstack-factory", "factory-scenarios")


def git(cwd: Path, *args: str) -> None:
    subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True)


@pytest.fixture
def repo(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    """A work tree whose origin is a local bare repository, isolated from the user's git config."""
    monkeypatch.setenv("GIT_CONFIG_GLOBAL", str(tmp_path / "gitconfig"))
    monkeypatch.setenv("GIT_CONFIG_NOSYSTEM", "1")
    git(tmp_path, "init", "--bare", "origin.git")
    work = tmp_path / "work"
    work.mkdir()
    git(work, "init")
    git(work, "remote", "add", "origin", str(tmp_path / "origin.git"))
    return work


def no_tags(tag: str) -> bool:
    return False


def tags(*existing: str) -> Callable[[str], bool]:
    return lambda tag: tag in existing


def kinds(failures: list[Failure]) -> set[tuple[str, str]]:
    return {(failure.kind, failure.subject) for failure in failures}


def write_plugins(root: Path, version: str) -> None:
    entry = {"name": "hstack", "source": "plugin"}
    entries = {".claude-plugin": {**entry, "version": version}, ".cursor-plugin": entry}
    for name, plugin in entries.items():
        marketplace = {
            "name": "hstack",
            "metadata": {"description": "d", "version": version},
            "plugins": [plugin],
        }
        path = root / name / "marketplace.json"
        path.parent.mkdir(parents=True)
        path.write_text(json.dumps(marketplace), encoding="utf-8")
    for name in (".claude-plugin", ".cursor-plugin", ".antigravity-plugin"):
        path = root / "plugin" / name / "plugin.json"
        path.parent.mkdir(parents=True)
        path.write_text(json.dumps({"name": "hstack", "version": version}), encoding="utf-8")


def set_cargo_version(root: Path, version: str) -> None:
    (root / "Cargo.toml").write_text(
        f'[workspace.package]\nversion = "{version}"\n', encoding="utf-8"
    )


def write_lock(root: Path, versions: dict[str, object]) -> None:
    blocks = ["version = 4"]
    for name in LOCK_PACKAGES:
        if name not in versions:
            continue
        value = versions[name]
        text = json.dumps(value) if isinstance(value, str) else str(value)
        blocks.append(f'[[package]]\nname = "{name}"\nversion = {text}')
    (root / "Cargo.lock").write_text("\n\n".join(blocks) + "\n", encoding="utf-8")


def write_release(root: Path, version: str) -> None:
    write_plugins(root, version)
    set_cargo_version(root, version)
    write_lock(root, {name: version for name in LOCK_PACKAGES})
    (root / "docs").mkdir(exist_ok=True)
    (root / "docs" / f"RELEASE-{version}.md").write_text("# notes\n", encoding="utf-8")


def set_field(root: Path, path: str, keys: tuple[str | int, ...], value: object) -> None:
    data = json.loads((root / path).read_text(encoding="utf-8"))
    node: Any = data
    for key in keys[:-1]:
        node = node[key]
    node[keys[-1]] = value
    (root / path).write_text(json.dumps(data), encoding="utf-8")


def test_release_passes_when_every_version_field_lock_and_notes_agree(tmp_path: Path) -> None:
    write_release(tmp_path, "0.6.0")
    assert check("0.6.0", tmp_path, no_tags) == []


@pytest.mark.parametrize(("path", "keys"), PLUGIN_FIELDS)
def test_release_names_the_one_plugin_field_that_differs(
    tmp_path: Path, path: str, keys: tuple[str | int, ...]
) -> None:
    write_release(tmp_path, "0.6.0")
    set_field(tmp_path, path, keys, "0.5.18")
    assert kinds(check("0.6.0", tmp_path, no_tags)) == {
        ("version", f"{path} {'.'.join(str(key) for key in keys)}")
    }


def test_release_fails_when_a_plugin_field_is_not_a_string(tmp_path: Path) -> None:
    write_release(tmp_path, "0.6.0")
    set_field(tmp_path, "plugin/.claude-plugin/plugin.json", ("version",), ["0.6.0"])
    assert kinds(check("0.6.0", tmp_path, no_tags)) == {
        ("version", "plugin/.claude-plugin/plugin.json version")
    }


def test_release_fails_when_a_plugin_field_is_missing(tmp_path: Path) -> None:
    write_release(tmp_path, "0.6.0")
    (tmp_path / "plugin/.antigravity-plugin/plugin.json").write_text("{}", encoding="utf-8")
    assert kinds(check("0.6.0", tmp_path, no_tags)) == {
        ("version", "plugin/.antigravity-plugin/plugin.json version")
    }


def test_release_names_the_cargo_toml_workspace_version(tmp_path: Path) -> None:
    write_release(tmp_path, "0.6.0")
    set_cargo_version(tmp_path, "0.5.18")
    assert kinds(check("0.6.0", tmp_path, no_tags)) == {
        ("version", "Cargo.toml workspace.package.version")
    }


@pytest.mark.parametrize("package", LOCK_PACKAGES)
def test_release_names_each_cargo_lock_entry_that_differs(tmp_path: Path, package: str) -> None:
    write_release(tmp_path, "0.6.0")
    write_lock(
        tmp_path,
        {"hstack-factory": "0.6.0", "factory-scenarios": "0.6.0", package: "0.5.18"},
    )
    assert kinds(check("0.6.0", tmp_path, no_tags)) == {
        ("version", f"Cargo.lock {package} version")
    }


@pytest.mark.parametrize("package", LOCK_PACKAGES)
def test_release_fails_when_a_cargo_lock_entry_is_missing(tmp_path: Path, package: str) -> None:
    write_release(tmp_path, "0.6.0")
    versions: dict[str, object] = {name: "0.6.0" for name in LOCK_PACKAGES}
    del versions[package]
    write_lock(tmp_path, versions)
    failures = check("0.6.0", tmp_path, no_tags)
    assert kinds(failures) == {("version", f"Cargo.lock {package} version")}
    assert "missing" in failures[0].detail


def test_release_fails_when_the_cargo_lock_file_is_missing(tmp_path: Path) -> None:
    write_release(tmp_path, "0.6.0")
    (tmp_path / "Cargo.lock").unlink()
    assert kinds(check("0.6.0", tmp_path, no_tags)) == {
        ("version", f"Cargo.lock {package} version") for package in LOCK_PACKAGES
    }


@pytest.mark.parametrize("problem", ["missing", "empty", "todo"])
def test_release_needs_non_empty_notes_without_a_todo_marker(tmp_path: Path, problem: str) -> None:
    write_release(tmp_path, "0.6.0")
    path = tmp_path / "docs/RELEASE-0.6.0.md"
    if problem == "missing":
        path.unlink()
    elif problem == "empty":
        path.write_text("", encoding="utf-8")
    else:
        path.write_text("# notes\n\nTODO(lead): finish this section\n", encoding="utf-8")
    assert kinds(check("0.6.0", tmp_path, no_tags)) == {
        ("notes", "docs/RELEASE-0.6.0.md")
    }


def test_release_refuses_an_existing_v_tag(tmp_path: Path) -> None:
    write_release(tmp_path, "0.6.0")
    assert kinds(check("0.6.0", tmp_path, tags("v0.6.0"))) == {("tag", "v0.6.0")}


def test_only_the_v_tag_counts(tmp_path: Path) -> None:
    write_release(tmp_path, "0.6.0")
    assert check("0.6.0", tmp_path, tags("factory-v0.6.0")) == []
    assert kinds(check("0.6.0", tmp_path, tags("v0.6.0"))) == {("tag", "v0.6.0")}


@pytest.mark.parametrize(
    "version",
    ["0.6.0-beta.1", "v0.6.0", "0.6", "0.6.0\n", "00.6.0", "0.06.0", "0.6.00", "0.6.0.1", "0.6.0 "],
)
def test_release_rejects_anything_but_plain_semver_without_leading_zeros(
    tmp_path: Path, version: str
) -> None:
    write_release(tmp_path, "0.6.0")
    assert kinds(check(version, tmp_path, no_tags)) == {("format", version)}


@pytest.mark.parametrize("version", ["0.0.0", "1.2.3", "10.20.30"])
def test_release_accepts_plain_semver(tmp_path: Path, version: str) -> None:
    write_release(tmp_path, version)
    assert check(version, tmp_path, no_tags) == []


def test_release_reports_every_problem_not_only_the_first(tmp_path: Path) -> None:
    write_release(tmp_path, "0.6.0")
    set_field(tmp_path, "plugin/.claude-plugin/plugin.json", ("version",), "0.5.18")
    set_cargo_version(tmp_path, "0.5.0")
    write_lock(tmp_path, {"hstack-factory": "0.6.0", "factory-scenarios": "0.5.0"})
    (tmp_path / "docs/RELEASE-0.6.0.md").write_text("TODO(lead)\n", encoding="utf-8")
    failures = check("0.6.0", tmp_path, tags("v0.6.0"))
    assert len(failures) == 5
    assert kinds(failures) == {
        ("version", "plugin/.claude-plugin/plugin.json version"),
        ("version", "Cargo.toml workspace.package.version"),
        ("version", "Cargo.lock factory-scenarios version"),
        ("notes", "docs/RELEASE-0.6.0.md"),
        ("tag", "v0.6.0"),
    }


def test_release_publishes_the_shared_tag_title_and_notes() -> None:
    assert release("0.6.0") == {
        "tag": "v0.6.0",
        "title": "hStack 0.6.0",
        "notes": "docs/RELEASE-0.6.0.md",
    }


def test_the_committed_version_fields_agree() -> None:
    manifest = json.loads((ROOT / "plugin/.claude-plugin/plugin.json").read_text(encoding="utf-8"))
    version = manifest["version"]
    failures = check(version, ROOT, no_tags)
    notes_path = f"docs/RELEASE-{version}.md"
    assert all(failure.kind == "notes" and failure.subject == notes_path for failure in failures)


def test_tags_on_origin_sees_only_tags_pushed_to_origin(repo: Path, tmp_path: Path) -> None:
    git(repo, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "--allow-empty", "-m", "c")
    git(repo, "tag", "v0.6.0")
    git(repo, "tag", "factory-v0.6.0")
    git(repo, "push", "origin", "refs/tags/v0.6.0")
    exists = tags_on_origin(repo)
    assert exists("v0.6.0") is True
    assert exists("v0.7.0") is False
    assert exists("factory-v0.6.0") is False
    git(repo, "remote", "set-url", "origin", str(tmp_path / "missing.git"))
    with pytest.raises(RuntimeError):
        exists("v0.6.0")


def test_main_prints_the_workflow_outputs_only_when_the_release_is_ready(
    repo: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    write_release(repo, "0.6.0")
    assert main(["--tags-from-git", "--", "0.6.0"], repo) == 0
    assert capsys.readouterr().out.splitlines() == [
        "tag=v0.6.0",
        "title=hStack 0.6.0",
        "notes=docs/RELEASE-0.6.0.md",
    ]
    set_field(repo, "plugin/.cursor-plugin/plugin.json", ("version",), "0.5.18")
    assert main(["--tags-from-git", "--", "0.6.0"], repo) == 1
    assert capsys.readouterr().out == ""


def test_main_reports_every_problem_to_stderr(
    repo: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    write_release(repo, "0.6.0")
    set_field(repo, "plugin/.claude-plugin/plugin.json", ("version",), "0.5.18")
    set_cargo_version(repo, "0.5.0")
    (repo / "docs/RELEASE-0.6.0.md").write_text("TODO(lead)\n", encoding="utf-8")
    assert main(["--tags-from-git", "--", "0.6.0"], repo) == 1
    captured = capsys.readouterr()
    assert captured.out == ""
    assert captured.err.splitlines() == [
        "version: plugin/.claude-plugin/plugin.json version is '0.5.18', expected '0.6.0'",
        "version: Cargo.toml workspace.package.version is '0.5.0', expected '0.6.0'",
        "notes: docs/RELEASE-0.6.0.md contains TODO(lead)",
    ]


def test_main_has_no_line_argument(repo: Path) -> None:
    write_release(repo, "0.6.0")
    with pytest.raises(SystemExit) as error:
        main(["skills", "0.6.0", "--tags-from-git"], repo)
    assert error.value.code == 2
