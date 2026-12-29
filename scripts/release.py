"""Release hStack from a Mac with Apple silicon, in two steps.

draft <version>    builds and tests the Mac program from a fresh clone of main, takes the two Linux
                   files that GitHub built and tested from the same commit, and uploads a draft
publish <version>  makes that draft public, which creates the tag. Run it only on the owner's yes.

There is no other way to release. Nothing is public before publish.

pack <folder>      builds, packs and tests the program for this Linux computer. The workflow of
                   GitHub runs it for each commit on main.
"""

import argparse
import hashlib
import io
import json
import os
import platform
import struct
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile
from collections.abc import Mapping
from pathlib import Path
from typing import Any

REPO = "hugues-vnsgn/hstack"
RUST = "1.100.0"
MAC = "aarch64-apple-darwin"
OLDEST_MACOS = "11.0"
# The static targets of Linux, by the name that Linux gives the processor.
LINUX = {"x86_64": "x86_64-unknown-linux-musl", "aarch64": "aarch64-unknown-linux-musl"}
# How the head of a Linux program names the processor.
ELF_MACHINES = {LINUX["x86_64"]: 62, LINUX["aarch64"]: 183}
LINUX_WORKFLOW = "linux.yml"
# The home folder of GitHub's Linux machines. The checkout and Rust are below it.
GITHUB_HOME = "/home/runner"
LICENSES = "THIRD-PARTY-LICENSES.txt"
PACKED = ["LICENSE", "hstack", LICENSES]
CHECKSUMS = "SHA256SUMS"


class Stop(Exception):
    """Why the release cannot go on."""


def run(*command: str | Path, cwd: Path | None = None, env: Mapping[str, str] | None = None) -> str:
    """Runs a command and gives its output. Its progress stays on the screen."""
    done = subprocess.run(command, cwd=cwd, env=env, stdout=subprocess.PIPE, text=True)
    if done.returncode != 0:
        # The end of it names what failed, such as a scenario.
        print(done.stdout[-20_000:], file=sys.stderr)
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


def build_environment(checkout: Path, target: str) -> dict[str, str]:
    """The environment of the build. No path of this computer may end up in a public file."""
    environment = {
        name: value
        for name, value in os.environ.items()
        if name not in {"CARGO_TARGET_DIR", "MACOSX_DEPLOYMENT_TARGET", "RUSTC_WRAPPER"}
        and not name.startswith(("CARGO_BUILD_", "CARGO_PROFILE_"))
    }
    pairs = [*(f"{folder}=/home" for folder in private_folders()), f"{checkout}=/hstack"]
    rust = [f"--remap-path-prefix={pair}" for pair in pairs]
    c = [f"-ffile-prefix-map={pair}" for pair in pairs]
    if target == LINUX["aarch64"]:
        # pcre2-sys leaves out the JIT of PCRE2 here, because it needs `__clear_cache` of libgcc.
        # Without it, the patterns that hide secrets give up on long texts that a Mac finishes.
        rust.append("-Clink-arg=-lgcc")
        c.append("-DSUPPORT_JIT=1")
    environment["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(rust)
    environment["CFLAGS"] = " ".join(c)
    return environment


def archive_name(version: str, target: str) -> str:
    return f"hstack-{version}-{target}.tar.gz"


def build(checkout: Path, target: str, archive: Path, unpacked: Path) -> Path:
    """Builds the program for a target, packs it, and gives the program from the packed file."""
    cargo = ["rustup", "run", RUST, "cargo"]
    package = ["--locked", "--package", "hstack-factory", "--bin", "hstack", "--target", target]
    environment = build_environment(checkout, target)
    run(*cargo, "build", "--release", *package, cwd=checkout, env=environment)
    built = checkout / "target" / target / "release"
    licenses = run(
        *cargo[:3], sys.executable, "scripts/third_party_licenses.py", target, cwd=checkout
    )
    (built / LICENSES).write_text(f"{licenses}\n", encoding="utf-8")

    def without_owner(entry: tarfile.TarInfo) -> tarfile.TarInfo:
        entry.uid = entry.gid = 0
        entry.uname = entry.gname = ""
        entry.mode = 0o755 if entry.name == "hstack" else 0o644
        return entry

    with tarfile.open(archive, "w:gz") as packed:
        for name in PACKED:
            folder = checkout if name == "LICENSE" else built
            packed.add(folder / name, name, filter=without_owner)
    unpacked.mkdir()
    run("tar", "-xzf", archive, "-C", unpacked)
    return unpacked / "hstack"


def run_scenarios(checkout: Path, program: Path, cage_must_work: bool = False) -> None:
    cargo = ["rustup", "run", RUST, "cargo", "test", "--locked"]
    tests = ["--package", "factory-scenarios", "--test", "scenarios"]
    env = {**os.environ, "HSTACK_BIN": str(program)}
    if cage_must_work:
        env["HSTACK_CAGE_MUST_WORK"] = "1"
    print(run(*cargo, *tests, cwd=checkout, env=env))


def check_paths(content: bytes, folders: list[str]) -> None:
    for folder in folders:
        if folder.encode() in content:
            raise Stop(f"The program holds the path {folder}.")


def check_version(program: Path, version: str) -> None:
    said = run(program, "--version")
    if said != f"hstack {version}":
        raise Stop(f"The program says {said!r}.")


def check_mac_program(program: Path, version: str) -> None:
    check_version(program, version)
    if f"minos {OLDEST_MACOS}\n" not in run("otool", "-l", program):
        raise Stop(f"The program is not built for macOS {OLDEST_MACOS}.")
    libraries = [line.split()[0] for line in run("otool", "-L", program).splitlines()[1:]]
    foreign = [name for name in libraries if not name.startswith(("/usr/lib/", "/System/"))]
    if foreign or not libraries:
        raise Stop(f"The program needs a library that macOS does not bring: {foreign}")
    check_paths(program.read_bytes(), private_folders())


def is_static(content: bytes, target: str) -> bool:
    """Whether this is a program for the processor of the target that no other file completes."""
    # 64 bits, and the lowest byte of a number first.
    if len(content) < 64 or not content.startswith(b"\x7fELF\x02\x01"):
        return False
    kind, machine = struct.unpack_from("<HH", content, 16)
    table: int = struct.unpack_from("<Q", content, 32)[0]
    size, count = struct.unpack_from("<HH", content, 54)
    # A program at a fixed address, and one that can be loaded anywhere.
    if kind not in (2, 3) or machine != ELF_MACHINES[target]:
        return False
    whole_entry = 56
    if size < whole_entry or not count or table + size * count > len(content):
        return False
    kinds = [struct.unpack_from("<I", content, table + size * at)[0] for at in range(count)]
    names_a_loader = 3
    return names_a_loader not in kinds


def check_linux_program(content: bytes, target: str, version: str, folders: list[str]) -> None:
    """Judges a Linux program by its bytes, because a Mac cannot run it."""
    if not is_static(content, target):
        raise Stop(f"This is no static program for {target}.")
    # The first words that a builder gets, from `rules.rs`.
    if f"These rules come from hStack {version}.".encode() not in content:
        raise Stop(f"The program for {target} is not version {version}.")
    check_paths(content, folders)


def checksums(folder: Path) -> str:
    """The text of SHA256SUMS for the other files of a folder."""
    files = sorted(path for path in folder.iterdir() if path.name != CHECKSUMS)
    return "".join(checksum(file.name, file.read_bytes()) for file in files)


def checksum(name: str, content: bytes) -> str:
    return f"{hashlib.sha256(content).hexdigest()}  {name}\n"


def ask_github(path: str) -> Any:
    return json.loads(run("gh", "api", f"repos/{REPO}/actions/{path}"))


def linux_run(commit: str) -> int:
    """The number of the finished run that built the Linux files from this commit on main."""
    asked = f"branch=main&event=push&head_sha={commit}&per_page=100"
    question = f"workflows/{LINUX_WORKFLOW}/runs?{asked}"
    # Look again at each answer, because a run of a pull request holds a program of its author.
    path = f".github/workflows/{LINUX_WORKFLOW}"
    wanted = {"event": "push", "head_branch": "main", "head_sha": commit, "path": path}
    runs = [
        found
        for found in ask_github(question)["workflow_runs"]
        if {name: found[name] for name in wanted} == wanted
        and all(
            (found[name] or {}).get("full_name") == REPO
            for name in ("repository", "head_repository")
        )
    ]
    if not runs:
        raise Stop(f"GitHub has no run of {LINUX_WORKFLOW} for {commit} on main.")
    newest = max(runs, key=lambda found: int(found["id"]))
    if newest["status"] != "completed":
        raise Stop(f"The Linux run is still going. Wait for it: {newest['html_url']}")
    if newest["conclusion"] != "success":
        raise Stop(f"The Linux run ended with {newest['conclusion']}: {newest['html_url']}")
    return int(newest["id"])


def download(artifact: dict[str, Any]) -> bytes:
    path = f"repos/{REPO}/actions/artifacts/{artifact['id']}/zip"
    done = subprocess.run(["gh", "api", path], stdout=subprocess.PIPE)
    if done.returncode != 0:
        raise Stop(f"gh api {path} ended with {done.returncode}")
    if artifact["digest"] != f"sha256:{hashlib.sha256(done.stdout).hexdigest()}":
        raise Stop(f"The download of {artifact['name']} is not what the run uploaded.")
    return done.stdout


def packed_program(archive: bytes) -> bytes:
    """The program in a release file. Nothing is unpacked, so no name can lead out of a folder."""
    with tarfile.open(fileobj=io.BytesIO(archive), mode="r:gz") as packed:
        entries = packed.getmembers()
        # A link has no content of its own, so `extractfile` would look for another file.
        if [entry.name for entry in entries] == PACKED and all(one.isreg() for one in entries):
            program = packed.extractfile("hstack")
            assert program is not None
            return program.read()
    raise Stop(f"A file for Linux holds other files than {', '.join(PACKED)}.")


def take_linux_files(commit: str, version: str, dist: Path) -> None:
    """Puts the Linux files that GitHub built and tested from this commit into the release.

    What comes from GitHub is only read and compared here. Nothing of it runs.
    """
    listed = ask_github(f"runs/{linux_run(commit)}/artifacts?per_page=100")["artifacts"]
    taken: dict[str, bytes] = {}
    for target in LINUX.values():
        name, wanted = archive_name(version, target), f"hstack-{target}-{commit}"
        # A second try of a run can leave two artifacts with one name.
        found = [one for one in listed if one["name"] == wanted and not one["expired"]]
        if not found:
            raise Stop(f"The Linux run has no file {wanted}. Run it again on GitHub.")
        artifact = download(max(found, key=lambda one: int(one["id"])))
        with zipfile.ZipFile(io.BytesIO(artifact)) as files:
            if sorted(files.namelist()) != sorted([CHECKSUMS, name]):
                raise Stop(f"{wanted} holds other files than {name} and {CHECKSUMS}.")
            taken[name], sums = files.read(name), files.read(CHECKSUMS)
        if sums != checksum(name, taken[name]).encode():
            raise Stop(f"{name} does not match its {CHECKSUMS}.")
        check_linux_program(packed_program(taken[name]), target, version, [GITHUB_HOME])
    for name, content in taken.items():
        (dist / name).write_bytes(content)


def pack(folder: str) -> None:
    if platform.system() != "Linux" or platform.machine() not in LINUX:
        raise Stop("Pack the Linux files on Linux with an x64 or arm64 processor.")
    checkout, dist = Path(__file__).resolve().parents[1], Path(folder).resolve()
    target = LINUX[platform.machine()]
    manifest = tomllib.loads((checkout / "Cargo.toml").read_text(encoding="utf-8"))
    version = manifest["workspace"]["package"]["version"]
    dist.mkdir()
    archive = dist / archive_name(version, target)
    with tempfile.TemporaryDirectory(prefix="hstack-pack-") as scratch:
        program = build(checkout, target, archive, Path(scratch).resolve() / "unpacked")
        (dist / CHECKSUMS).write_text(checksums(dist), encoding="utf-8")
        check_version(program, version)
        check_linux_program(program.read_bytes(), target, version, private_folders())
        run_scenarios(checkout, program, cage_must_work=True)
    # What hides secrets must be as good as in the other builds of the program.
    tests = ["--package", "hstack-factory", "--test", "text_speed", "--test", "text_parity"]
    cargo = ["rustup", "run", RUST, "cargo", "test", "--locked", "--target", target]
    print(run(*cargo, *tests, cwd=checkout, env=build_environment(checkout, target)))
    print(f"Packed and tested {archive}")


def draft(version: str) -> None:
    refuse_second_release(f"v{version}")
    if (sys.platform, platform.machine()) != ("darwin", "arm64"):
        raise Stop("Build the release on a Mac with Apple silicon.")
    folder = Path(tempfile.mkdtemp(prefix="hstack-release-")).resolve()
    checkout, dist = folder / "hstack", folder / "dist"
    run("git", "clone", "--quiet", "--branch", "main", f"https://github.com/{REPO}.git", checkout)
    commit = run("git", "rev-parse", "HEAD", cwd=checkout)
    print(f"Releasing {version} from {commit} in {folder}")
    ready = run(
        sys.executable, "scripts/release_check.py", "--tags-from-git", version, cwd=checkout
    )
    facts = dict(line.split("=", 1) for line in ready.splitlines())

    dist.mkdir()
    take_linux_files(commit, version, dist)
    program = build(checkout, MAC, dist / archive_name(version, MAC), folder / "unpacked")
    (dist / CHECKSUMS).write_text(checksums(dist), encoding="utf-8")
    check_mac_program(program, version)
    run_scenarios(checkout, program)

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
    steps = {"draft": draft, "publish": publish, "pack": pack}
    parser.add_argument("step", choices=list(steps))
    parser.add_argument("what", metavar="version|folder")
    args = parser.parse_args()
    try:
        steps[args.step](args.what)
    except Stop as stop:
        print(f"release: {stop}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
