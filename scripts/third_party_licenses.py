"""Print the license texts of everything that is linked into the hstack program for one target.

The release archive carries this text. A crate or a piece of C code without one is an error.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

LICENSE_FILE = re.compile(r"(licen[cs]e|copying|notice|unlicense|copyright)", re.IGNORECASE)
# These two ship inside pcre2-sys and have their license only in the head of each source file.
C_CODE = {
    "PCRE2": "upstream/src/pcre2_match.c",
    "sljit, inside PCRE2": "upstream/deps/sljit/sljit_src/sljitLir.c",
}
# A static Linux program contains musl. The package with its headers brings the license.
MUSL_LICENSE = Path("/usr/share/doc/musl-dev/copyright")


def _cargo(*args: str) -> str:
    return subprocess.run(["cargo", *args], check=True, stdout=subprocess.PIPE, text=True).stdout


def _head_comments(source: Path) -> str:
    match = re.match(r"\s*(?:/\*.*?\*/\s*)+", source.read_text(encoding="utf-8"), re.DOTALL)
    text = match.group(0).strip() if match else ""
    if "Redistribution and use" not in text:
        raise SystemExit(f"{source} does not begin with a license")
    return text


def main(target: str) -> None:
    tree = _cargo(
        *("tree", "--locked", "--package", "hstack-factory", "--edges", "normal"),
        *("--target", target, "--prefix", "none", "--format", "{p}"),
    )
    linked = {tuple(line.split()[:2]) for line in tree.splitlines()}
    linked = {crate for crate in linked if crate[0] != "hstack-factory"}
    users: dict[str, list[str]] = {}
    for package in json.loads(_cargo("metadata", "--locked", "--format-version", "1"))["packages"]:
        name = f"{package['name']} {package['version']}"
        key = (package["name"], f"v{package['version']}")
        if key not in linked:
            continue
        linked.remove(key)
        folder = Path(package["manifest_path"]).parent
        files = sorted(file for file in folder.iterdir() if LICENSE_FILE.search(file.name))
        if not files:
            raise SystemExit(f"{name} has no license file")
        for file in files:
            text = file.read_text(encoding="utf-8").strip()
            users.setdefault(text, []).append(f"{name} ({package['license']})")
        if package["name"] == "pcre2-sys":
            for part, path in C_CODE.items():
                users.setdefault(_head_comments(folder / path), []).append(part)
    if target.endswith("-musl"):
        users.setdefault(MUSL_LICENSE.read_text(encoding="utf-8").strip(), []).append("musl")
    if linked:
        raise SystemExit(f"no license was found for {sorted(linked)}")
    print("The hstack program contains the Rust standard library (MIT OR Apache-2.0), SQLite, which")
    print("is in the public domain, and the packages below. Each text stands under its packages.")
    for text, names in users.items():
        print(f"\n{'=' * 80}\n" + "\n".join(names) + f"\n{'-' * 80}\n{text}")


if __name__ == "__main__":
    main(*sys.argv[1:])
