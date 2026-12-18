import ast
import sys
from graphlib import TopologicalSorter
from pathlib import Path

FACTORY = Path(__file__).resolve().parent.parent / "factory"


def _imports(path: Path) -> set[str]:
    names: set[str] = set()
    for node in ast.walk(ast.parse(path.read_text(encoding="utf-8"))):
        if isinstance(node, ast.Import):
            names.update(alias.name for alias in node.names)
        elif isinstance(node, ast.ImportFrom):
            assert node.level == 0 and node.module, f"{path.name}: relative import"
            names.add(node.module)
    return names


def test_factory_imports_only_the_stdlib_and_itself_without_cycles() -> None:
    allowed = sys.stdlib_module_names | {"factory"}
    graph: dict[str, set[str]] = {}
    for path in sorted(FACTORY.glob("*.py")):
        imports = _imports(path)
        assert {name for name in imports if name.split(".")[0] not in allowed} == set(), path.name
        graph[path.stem] = {
            name.removeprefix("factory.") for name in imports if name.startswith("factory.")
        }
    assert {"store", "gates", "drivers", "engine"} <= graph.keys()
    assert set(TopologicalSorter(graph).static_order()) == graph.keys()
