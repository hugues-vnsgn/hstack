"""Release hStack from a Mac with Apple silicon, in two steps.

draft <version>    builds and tests the program from a fresh clone of main, and uploads a draft
publish <version>  makes that draft public, which creates the tag. Run it only on the owner's yes.

There is no other way to release. Nothing is public before publish.
"""

import argparse
import hashlib
import json
import os
import platform
import subprocess
import sys
import tempfile
from collections.abc import Mapping
from pathlib import Path

REPO = "hugues-vnsgn/hstack"
RUST = "1.100.0"
TARGET = "aarch64-apple-darwin"
OLDEST_MACOS = "11.0"
CHECKSUMS = "SHA256SUMS"


class Stop(Exception):
    """Why the release cannot go on."""


def run(*command: str | Path, cwd: Path | None = None, env: Mapping[str, str] | None = None) -> str:
    """Runs a command and gives its output. Its progress stays on the screen."""
    done = subprocess.run(command, cwd=cwd, env=env, stdout=subprocess.PIPE, text=True)
    if done.returncode != 0:
        raise Stop(f"{' '.join(map(str, command))} ended with {done.returncode}")
    return done.stdout.strip()


def tag_commit(tag: str) -> str | None:
    """The commit of a tag on GitHub."""
    refs = run("git", "ls-remote", "--tags", f"https://github.com/{REPO}.git", tag, f"{tag}^{{}}")
    return refs.splitlines()[-1].split()[0] if refs else None


def refuse_second_release(tag: str) -> None:
    """GitHub allows two drafts with one tag, and publish could then take the wrong one."""
    listed = run(
        "gh", "release", "list", "--repo", REPO, "--limit", "1000", "--json", "tagName,isDraft"
    )
    for release in json.loads(listed):
        if release["tagName"] == tag:
            kind = "a draft. Delete it on GitHub first" if release["isDraft"] else "public already"
            raise Stop(f"{tag} is {kind}.")


def private_folders() -> list[str]:
    """The folders of this computer whose paths the compiler can write into the program."""
    tools = [os.environ.get(name) for name in ("CARGO_HOME", "RUSTUP_HOME")]
    return [str(Path.home()), *(folder for folder in tools if folder)]


def build_environment(checkout: Path) -> dict[str, str]:
    """The environment of the build. No path of this computer may end up in a public file."""
    environment = {
        name: value
        for name, value in os.environ.items()
        if name not in {"CARGO_TARGET_DIR", "MACOSX_DEPLOYMENT_TARGET", "RUSTC_WRAPPER"}
        and not name.startswith(("CARGO_BUILD_", "CARGO_PROFILE_"))
    }
    pairs = [*(f"{folder}=/home" for folder in private_folders()), f"{checkout}=/hstack"]
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(f"--remap-path-prefix={p}" for p in pairs)
    environment["CFLAGS"] = " ".join(f"-ffile-prefix-map={pair}" for pair in pairs)
    return environment


def check_program(program: Path, version: str) -> None:
    said = run(program, "--version")
    if said != f"hstack {version}":
        raise Stop(f"The program says {said!r}.")
    if f"minos {OLDEST_MACOS}\n" not in run("otool", "-l", program):
        raise Stop(f"The program is not built for macOS {OLDEST_MACOS}.")
    libraries = [line.split()[0] for line in run("otool", "-L", program).splitlines()[1:]]
    foreign = [name for name in libraries if not name.startswith(("/usr/lib/", "/System/"))]
    if foreign or not libraries:
        raise Stop(f"The program needs a library that macOS does not bring: {foreign}")
    content = program.read_bytes()
    for folder in private_folders():
        if folder.encode() in content:
            raise Stop(f"The program holds the path {folder}.")


def checksums(folder: Path) -> str:
    """The text of SHA256SUMS for the other files of a folder."""
    files = sorted(path for path in folder.iterdir() if path.name != CHECKSUMS)
    return "".join(f"{hashlib.sha256(f.read_bytes()).hexdigest()}  {f.name}\n" for f in files)


def draft(version: str) -> None:
    refuse_second_release(f"v{version}")
    if (sys.platform, platform.machine()) != ("darwin", "arm64"):
        raise Stop("Build the release on a Mac with Apple silicon.")
    folder = Path(tempfile.mkdtemp(prefix="hstack-release-")).resolve()
    checkout, dist, unpacked = folder / "hstack", folder / "dist", folder / "unpacked"
    run("git", "clone", "--quiet", "--branch", "main", f"https://github.com/{REPO}.git", checkout)
    commit = run("git", "rev-parse", "HEAD", cwd=checkout)
    print(f"Releasing {version} from {commit} in {folder}")
    ready = run(
        sys.executable, "scripts/release_check.py", "--tags-from-git", version, cwd=checkout
    )
    facts = dict(line.split("=", 1) for line in ready.splitlines())

    environment = build_environment(checkout)
    cargo = ["rustup", "run", RUST, "cargo"]
    package = ["--locked", "--package", "hstack-factory", "--bin", "hstack"]
    run(*cargo, "build", "--release", *package, cwd=checkout, env=environment)
    built = checkout / "target/release"
    licenses = run(
        *cargo[:3], sys.executable, "scripts/third_party_licenses.py", TARGET, cwd=checkout
    )
    (built / "THIRD-PARTY-LICENSES.txt").write_text(f"{licenses}\n", encoding="utf-8")
    dist.mkdir()
    archive = dist / f"hstack-{version}-{TARGET}.tar.gz"
    names = ["LICENSE", "-C", str(built), "hstack", "THIRD-PARTY-LICENSES.txt"]
    run("tar", "-czf", archive, "--no-mac-metadata", *names, cwd=checkout)
    (dist / CHECKSUMS).write_text(checksums(dist), encoding="utf-8")

    unpacked.mkdir()
    run("tar", "-xzf", archive, "-C", unpacked)
    program = unpacked / "hstack"
    check_program(program, version)
    scenarios = [
        *cargo,
        "test",
        "--locked",
        "--package",
        "factory-scenarios",
        "--test",
        "scenarios",
    ]
    print(run(*scenarios, cwd=checkout, env={**os.environ, "HSTACK_BIN": str(program)}))

    files = sorted(dist.iterdir())
    tag, notes = facts["tag"], checkout / facts["notes"]
    create = ["gh", "release", "create", tag, "--repo", REPO, "--draft", "--target", commit]
    run(*create, "--title", facts["title"], "--notes-file", notes, *files)
    print(f"{tag} is a draft of {commit}. On the owner's yes: scripts/release.py publish {version}")


def publish(version: str) -> None:
    tag = f"v{version}"
    if there := tag_commit(tag):
        raise Stop(f"{tag} is public already, on {there}.")
    fields = "isDraft,targetCommitish"
    release = json.loads(run("gh", "release", "view", tag, "--repo", REPO, "--json", fields))
    commit = release["targetCommitish"]
    if not release["isDraft"]:
        raise Stop(f"{tag} is no draft.")
    with tempfile.TemporaryDirectory() as folder:
        run("gh", "release", "download", tag, "--repo", REPO, "--dir", folder)
        if (Path(folder) / CHECKSUMS).read_text(encoding="utf-8") != checksums(Path(folder)):
            raise Stop(f"A file of the draft does not match its {CHECKSUMS}.")
    run("gh", "release", "edit", tag, "--repo", REPO, "--draft=false", "--latest")
    if tag_commit(tag) != commit:
        raise Stop(f"{tag} is public, but not on {commit}. Look at it on GitHub.")
    print(f"Released {tag} at {commit}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    parser.add_argument("step", choices=["draft", "publish"])
    parser.add_argument("version")
    args = parser.parse_args()
    try:
        {"draft": draft, "publish": publish}[args.step](args.version)
    except Stop as stop:
        print(f"release: {stop}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
