import json
import os
import subprocess
import sys
import time
from pathlib import Path
from typing import Any


def record(root: Path, name: str, args: list[str], stdin: str) -> None:
    entry = {
        "cli": name,
        "argv": args,
        "pid": os.getpid(),
        "cwd": os.getcwd(),
        "stdin": stdin,
        "env": {
            key: os.environ.get(key)
            for key in ("HINDSIGHT_DISABLE_HOOKS", "HSTACK_WORKER", "RIG_MARK")
        },
        "env_names": sorted(os.environ),
    }
    with (root / "calls.jsonl").open("a", encoding="utf-8") as log:
        log.write(json.dumps(entry) + "\n")


def spawn_sleep(root: Path, name: str, seconds: float, detached: bool) -> None:
    child = subprocess.Popen(["/bin/sleep", str(seconds)], start_new_session=detached)
    (root / name).write_text(str(child.pid))


def main(root: Path, name: str, args: list[str]) -> int:
    plan: dict[str, Any] = json.loads((root / "plan.json").read_text(encoding="utf-8"))
    if args[:1] == ["usage"]:
        record(root, name, args, "")
        sys.stdout.write(plan.get("usage") or "")
        return 0 if plan.get("usage") else 1
    time.sleep(plan.get("read_delay", 0))
    stdin = sys.stdin.read()
    if "child" in plan:
        spawn_sleep(root, "child.pid", plan["child"], detached=False)
    if "detached" in plan:
        spawn_sleep(root, "detached.pid", plan["detached"], detached=True)
    if "mkdir" in plan:
        Path(plan["mkdir"]).mkdir()
    record(root, name, args, stdin)
    if "become" in plan:
        os.execv(plan["become"][0], plan["become"])
    lines = plan.get("stdout", "").splitlines(keepends=True)
    held = lines[-1:] if plan.get("hold_last_line") else []
    sys.stdout.write("".join(lines[: len(lines) - len(held)]))
    sys.stdout.flush()
    while held and not (root / "release").exists():
        time.sleep(0.02)
    time.sleep(plan.get("sleep", 0))
    sys.stdout.write("".join(held))
    sys.stderr.write(plan.get("stderr", ""))
    return int(plan.get("exit", 0))


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1]), sys.argv[2], sys.argv[3:]))
