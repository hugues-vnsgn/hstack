import json
import subprocess
from collections.abc import Callable
from pathlib import Path
from typing import Any

import pytest

from scripts.release_check import Failure, check, main, release, tags_on_origin

ROOT = Path(__file__).resolve().parent.parent

SKILLS_FIELDS: list[tuple[str, tuple[str | int, ...]]] = [
    (".claude-plugin/marketplace.json", ("metadata", "version")),
    (".claude-plugin/marketplace.json", ("plugins", 0, "version")),
    (".cursor-plugin/marketplace.json", ("metadata", "version")),
    ("plugin/.claude-plugin/plugin.json", ("version",)),
    ("plugin/.cursor-plugin/plugin.json", ("version",)),
    ("plugin/.antigravity-plugin/plugin.json", ("version",)),
]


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


def write_skills(root: Path, version: str) -> None:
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
    (root / "docs").mkdir(exist_ok=True)
    (root / "docs" / f"RELEASE-{version}.md").write_text("# notes\n", encoding="utf-8")


def write_factory(root: Path, pyproject_version: str, notes_version: str) -> None:
    (root / "pyproject.toml").write_text(
        f'[project]\nname = "hstack-factory"\nversion = "{pyproject_version}"\n', encoding="utf-8"
    )
    (root / "docs").mkdir(exist_ok=True)
    (root / "docs" / f"RELEASE-factory-{notes_version}.md").write_text("# n\n", encoding="utf-8")


def set_field(root: Path, path: str, keys: tuple[str | int, ...], value: object) -> None:
    data = json.loads((root / path).read_text(encoding="utf-8"))
    node: Any = data
    for key in keys[:-1]:
        node = node[key]
    node[keys[-1]] = value
    (root / path).write_text(json.dumps(data), encoding="utf-8")


def test_skills_release_passes_when_every_version_field_and_notes_agree(tmp_path: Path) -> None:
    write_skills(tmp_path, "0.6.0")
    assert check("skills", "0.6.0", tmp_path, no_tags) == []


@pytest.mark.parametrize(("path", "keys"), SKILLS_FIELDS)
def test_skills_release_names_the_one_field_that_differs(
    tmp_path: Path, path: str, keys: tuple[str | int, ...]
) -> None:
    write_skills(tmp_path, "0.6.0")
    set_field(tmp_path, path, keys, "0.5.18")
    assert kinds(check("skills", "0.6.0", tmp_path, no_tags)) == {
        ("version", f"{path} {'.'.join(str(key) for key in keys)}")
    }


def test_skills_release_fails_when_a_field_is_not_a_string(tmp_path: Path) -> None:
    write_skills(tmp_path, "0.6.0")
    set_field(tmp_path, "plugin/.claude-plugin/plugin.json", ("version",), ["0.6.0"])
    assert kinds(check("skills", "0.6.0", tmp_path, no_tags)) == {
        ("version", "plugin/.claude-plugin/plugin.json version")
    }


def test_skills_release_fails_when_a_field_is_missing(tmp_path: Path) -> None:
    write_skills(tmp_path, "0.6.0")
    (tmp_path / "plugin/.antigravity-plugin/plugin.json").write_text("{}", encoding="utf-8")
    assert kinds(check("skills", "0.6.0", tmp_path, no_tags)) == {
        ("version", "plugin/.antigravity-plugin/plugin.json version")
    }


@pytest.mark.parametrize("notes", ["missing", "empty"])
def test_skills_release_needs_non_empty_notes(tmp_path: Path, notes: str) -> None:
    write_skills(tmp_path, "0.6.0")
    path = tmp_path / "docs/RELEASE-0.6.0.md"
    if notes == "missing":
        path.unlink()
    else:
        path.write_text("", encoding="utf-8")
    assert kinds(check("skills", "0.6.0", tmp_path, no_tags)) == {
        ("notes", "docs/RELEASE-0.6.0.md")
    }


def test_skills_release_refuses_an_existing_v_tag(tmp_path: Path) -> None:
    write_skills(tmp_path, "0.6.0")
    assert kinds(check("skills", "0.6.0", tmp_path, tags("v0.6.0"))) == {("tag", "v0.6.0")}


def test_each_line_looks_up_only_its_own_tag(tmp_path: Path) -> None:
    write_skills(tmp_path, "0.2.0")
    write_factory(tmp_path, "0.2.0", "0.2.0")
    assert check("skills", "0.2.0", tmp_path, tags("factory-v0.2.0")) == []
    assert check("factory", "0.2.0", tmp_path, tags("v0.2.0")) == []


@pytest.mark.parametrize("version", ["0.6.0-beta.1", "v0.6.0", "0.6", "0.6.0\n"])
def test_skills_release_rejects_anything_but_plain_semver(tmp_path: Path, version: str) -> None:
    write_skills(tmp_path, "0.6.0")
    assert kinds(check("skills", version, tmp_path, no_tags)) == {("format", version)}


@pytest.mark.parametrize(
    ("version", "pyproject"),
    [
        ("0.2.0", "0.2.0"),
        ("0.2.0-beta.2", "0.2.0b2"),
        ("0.2.0-beta.2", "0.2.0-beta.2"),
        ("0.2.0-alpha.1", "0.2.0a1"),
        ("0.2.0-rc.3", "0.2.0rc3"),
    ],
)
def test_factory_release_accepts_the_version_or_its_pep440_form(
    tmp_path: Path, version: str, pyproject: str
) -> None:
    write_factory(tmp_path, pyproject, version)
    assert check("factory", version, tmp_path, no_tags) == []


@pytest.mark.parametrize(
    ("version", "pyproject"), [("0.2.0", "0.1.0"), ("0.2.0-beta.2", "0.2.0b1")]
)
def test_factory_release_fails_when_pyproject_differs(
    tmp_path: Path, version: str, pyproject: str
) -> None:
    write_factory(tmp_path, pyproject, version)
    assert kinds(check("factory", version, tmp_path, no_tags)) == {
        ("version", "pyproject.toml project.version")
    }


def test_factory_release_needs_its_own_notes_file(tmp_path: Path) -> None:
    write_factory(tmp_path, "0.2.0", "0.1.0")
    (tmp_path / "docs/RELEASE-0.2.0.md").write_text("# skills notes\n", encoding="utf-8")
    assert kinds(check("factory", "0.2.0", tmp_path, no_tags)) == {
        ("notes", "docs/RELEASE-factory-0.2.0.md")
    }


def test_factory_release_refuses_an_existing_factory_tag(tmp_path: Path) -> None:
    write_factory(tmp_path, "0.2.0", "0.2.0")
    assert kinds(check("factory", "0.2.0", tmp_path, tags("factory-v0.2.0"))) == {
        ("tag", "factory-v0.2.0")
    }


def test_factory_release_rejects_a_malformed_version(tmp_path: Path) -> None:
    write_factory(tmp_path, "0.2.0", "0.2.0")
    assert kinds(check("factory", "factory-v0.2.0", tmp_path, no_tags)) == {
        ("format", "factory-v0.2.0")
    }


def test_skills_release_publishes_a_v_tag_that_is_never_marked_latest() -> None:
    assert release("skills", "0.6.0") == {
        "tag": "v0.6.0",
        "title": "hStack Skills v0.6.0",
        "notes": "docs/RELEASE-0.6.0.md",
        "latest": "false",
    }


def test_factory_release_publishes_a_factory_tag_with_the_default_latest() -> None:
    assert release("factory", "0.2.0-beta.1") == {
        "tag": "factory-v0.2.0-beta.1",
        "title": "hStack AI Software Factory v0.2.0-beta.1",
        "notes": "docs/RELEASE-factory-0.2.0-beta.1.md",
        "latest": "auto",
    }


def test_the_committed_skills_manifests_agree_on_one_version_with_notes() -> None:
    manifest = json.loads((ROOT / "plugin/.claude-plugin/plugin.json").read_text(encoding="utf-8"))
    assert check("skills", manifest["version"], ROOT, no_tags) == []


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
    write_skills(repo, "0.6.0")
    assert main(["skills", "0.6.0", "--tags-from-git"], repo) == 0
    assert capsys.readouterr().out.splitlines() == [
        "tag=v0.6.0",
        "title=hStack Skills v0.6.0",
        "notes=docs/RELEASE-0.6.0.md",
        "latest=false",
    ]
    set_field(repo, "plugin/.cursor-plugin/plugin.json", ("version",), "0.5.18")
    assert main(["skills", "0.6.0", "--tags-from-git"], repo) == 1
    assert capsys.readouterr().out == ""
