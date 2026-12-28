import importlib.util
import shutil
import subprocess
import sys
from collections.abc import Callable
from pathlib import Path

import pytest

PARITY = Path(__file__).with_name("parity")
Table = list[list[str]]


def run(tests: Path, *flags: str) -> subprocess.CompletedProcess[str]:
    script = tests / "parity" / "check_port_table.py"
    return subprocess.run(
        [sys.executable, str(script), *flags], capture_output=True, text=True, check=False
    )


def test_the_port_table_names_a_home_for_every_python_test() -> None:
    done = run(PARITY.parent)
    assert done.returncode == 0, done.stderr


def _remove(rows: Table) -> None:
    del rows[1]


def _rename_test(rows: Table) -> None:
    rows[1][1] = "test_that_is_gone"


def _repeat(rows: Table) -> None:
    rows.append(rows[1])


def _set(column: int, value: str) -> Callable[[Table], None]:
    def change(rows: Table) -> None:
        rows[1][column] = value

    return change


def _drop_without_reason(rows: Table) -> None:
    rows[1][3:5] = ["dropped", ""]


@pytest.mark.parametrize(
    ("change", "message"),
    [
        (_remove, "no row for"),
        (_rename_test, "a test that is gone"),
        (_repeat, "a second row"),
        (_set(3, "rust:nowhere"), "unknown goes_to 'rust:nowhere'"),
        (_set(3, "parity:nothing"), "unknown goes_to 'parity:nothing'"),
        (_set(3, ""), "unknown goes_to ''"),
        (_drop_without_reason, "dropped without a reason"),
        (_set(5, "yes"), "no Rust test or scenario 'yes'"),
        (_set(5, "text::json::tests::gone"), "no Rust test or scenario 'text::json::tests::gone'"),
    ],
)
def test_a_wrong_table_is_refused(
    tmp_path: Path, change: Callable[[Table], None], message: str
) -> None:
    tests = tmp_path / "tests"
    shutil.copytree(PARITY, tests / "parity", ignore=shutil.ignore_patterns("answers"))
    for path in PARITY.parent.glob("test_*.py"):
        shutil.copy(path, tests)
    (tmp_path / "crates").symlink_to(PARITY.parents[1] / "crates")
    table = tests / "parity" / "port-table.tsv"
    rows = [line.split("\t") for line in table.read_text(encoding="utf-8").splitlines()]
    assert run(tests).returncode == 0

    change(rows)
    table.write_text("".join("\t".join(row) + "\n" for row in rows), encoding="utf-8")

    done = run(tests)
    assert done.returncode == 1
    assert message in done.stderr


def test_final_asks_that_each_row_is_done(tmp_path: Path) -> None:
    spec = importlib.util.spec_from_file_location("check", PARITY / "check_port_table.py")
    assert spec is not None and spec.loader is not None
    check = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(check)
    (tmp_path / "test_a.py").write_text("import factory\ndef test_one(): ...\n")
    (tmp_path / "test_b.py").write_text("def test_that_needs_no_row(): ...\n")
    table = tmp_path / "port-table.tsv"
    head = "\t".join(check.COLUMNS)

    crates = tmp_path / "crates"
    (crates / "factory" / "src").mkdir(parents=True)
    (crates / "factory" / "src" / "a.rs").write_text(
        "mod early {}\n#[test]\nfn outer() {}\n"
        "mod tests {\n    #[test]\n    #[ignore = \"slow\"]\n"
        "    fn inner() {}\n    fn helper() {}\n}\n"
    )
    (crates / "scenarios" / "tests").mkdir(parents=True)
    (crates / "scenarios" / "tests" / "b.rs").write_text('Scenario {\n    name: "story",\n}\n')
    assert check.rust_tests(crates) == {"a::outer", "a::tests::inner", "story"}

    table.write_text(f"{head}\ntest_a.py\ttest_one\tx\tscenario\t\t\n")
    assert check.problems(tmp_path, tmp_path, crates, final=False) == []
    (missing,) = check.problems(tmp_path, tmp_path, crates, final=True)
    assert missing.endswith("test_a.py test_one: not done")

    table.write_text(f"{head}\ntest_a.py\ttest_one\tx\tscenario\t\ta::tests::inner, story\n")
    assert check.problems(tmp_path, tmp_path, crates, final=True) == []

    table.write_text(f"{head}\ntest_a.py\ttest_one\tx\tdropped\tthe compiler sees to it\t\n")
    assert check.problems(tmp_path, tmp_path, crates, final=True) == []
