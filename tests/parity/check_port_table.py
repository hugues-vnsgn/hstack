"""Check that port-table.tsv says where each Python test goes in the Rust factory.

    python3 tests/parity/check_port_table.py [--final]

`--final` also asks that each row is done, which must hold before the Python source goes.
"""

import argparse
import ast
import csv
import sys
from collections import Counter
from collections.abc import Iterator, Sequence
from pathlib import Path

HERE = Path(__file__).resolve().parent
COLUMNS = ["file", "test", "area", "goes_to", "reason", "done"]
MODULES = {
    "types": (),
    "text": ("redact", "private_paths", "json"),
    "config": ("repo", "spec", "holdout"),
    "store": ("ledger", "lock", "migrate", "json_import"),
    "os": ("process", "cage", "fs"),
    "git": (),
    "gates": (),
    "drivers": ("claude", "agy"),
    "forge": (),
    "engine": ("run", "resume", "publish", "merge", "doctor", "holdout", "briefs", "draft"),
    "board": (),
    "mcp": (),
    "cli": (),
}


def _imports_factory(tree: ast.Module) -> bool:
    for node in ast.walk(tree):
        names: list[str] = []
        if isinstance(node, ast.Import):
            names = [alias.name for alias in node.names]
        elif isinstance(node, ast.ImportFrom) and node.level == 0:
            names = [node.module or ""]
        if any(name.partition(".")[0] == "factory" for name in names):
            return True
    return False


def python_tests(tests: Path) -> Iterator[tuple[str, str]]:
    """Give the file and name of each test function in a file that imports `factory`."""
    for path in sorted(tests.glob("test_*.py")):
        tree = ast.parse(path.read_text(encoding="utf-8"), str(path))
        if not _imports_factory(tree):
            continue
        for node in ast.walk(tree):
            if isinstance(node, ast.FunctionDef | ast.AsyncFunctionDef) and node.name.startswith(
                "test_"
            ):
                yield path.name, node.name


def homes(cases: Path) -> set[str]:
    """Give each value that `goes_to` may have."""
    modules = {f"rust:{name}" for name in MODULES}
    inner = {f"rust:{name}::{part}" for name, parts in MODULES.items() for part in parts}
    areas = {f"parity:{path.stem}" for path in cases.glob("*.jsonl")}
    return {"scenario", "dropped"} | modules | inner | areas


def problems(tests: Path, parity: Path, final: bool) -> list[str]:
    with (parity / "port-table.tsv").open(encoding="utf-8", newline="") as stream:
        header, *rows = csv.reader(stream, delimiter="\t", quoting=csv.QUOTE_NONE)
    if header != COLUMNS:
        return [f"the columns must be {', '.join(COLUMNS)}"]
    found: list[str] = []
    known = homes(parity / "cases")
    held: Counter[tuple[str, str]] = Counter()
    for number, row in enumerate(rows, 2):
        if len(row) != len(COLUMNS):
            found.append(f"line {number}: {len(row)} columns, expected {len(COLUMNS)}")
            continue
        file, test, area, goes_to, reason, done = (cell.strip() for cell in row)
        where = f"line {number}: {file} {test}"
        held[file, test] += 1
        if not area:
            found.append(f"{where}: no area")
        if goes_to not in known:
            found.append(f"{where}: unknown goes_to {goes_to!r}")
        if goes_to == "dropped" and not reason:
            found.append(f"{where}: dropped without a reason")
        if final and not done:
            found.append(f"{where}: not done")
    wanted = Counter(python_tests(tests))
    found += [f"no row for {file} {test}" for file, test in sorted((wanted - held).elements())]
    found += [
        f"a row for a test that is gone, or a second row: {file} {test}"
        for file, test in sorted((held - wanted).elements())
    ]
    return found


def main(argv: Sequence[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--final", action="store_true", help="also ask that each row is done")
    args = parser.parse_args(argv)
    found = problems(HERE.parent, HERE, args.final)
    for problem in found:
        print(problem, file=sys.stderr)
    print(f"port table: {len(found)} problem(s)" if found else "port table: ok")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
