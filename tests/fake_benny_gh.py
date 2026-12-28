"""The part of gh that benny uses, on a JSON file. It has no network and no login."""

import json
import os
import sys
import time
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

URL = "https://github.com/acme/shop/issues/"


def main(root: Path, args: list[str]) -> int:
    path = root / "gh.json"
    state: dict[str, Any] = json.loads(path.read_text("utf-8"))
    stdin = sys.stdin.read()
    options = {args[i]: args[i + 1] for i in range(len(args) - 1) if args[i].startswith("--")}
    command = " ".join(args[:2])
    with (root / "gh.jsonl").open("a", encoding="utf-8") as log:
        entry = {"argv": args, "stdin": stdin, "env": dict(os.environ), "cwd": os.getcwd()}
        log.write(json.dumps(entry) + "\n")
    faults = state["faults"].get(command) or []
    fault = faults.pop(0) if faults else state["always"].get(command, "")
    issues: list[dict[str, Any]] = state["issues"]
    out = ""
    if not fault or fault.endswith("-after"):
        if command == "repo view":
            out = json.dumps({"visibility": state["visibility"]})
        elif command == "issue list":
            wanted = [i for i in issues if options["--state"] == "all" or i["state"] == "OPEN"]
            shown = wanted[::-1][: int(options["--limit"])]
            out = json.dumps([{key: i[key] for key in options["--json"].split(",")} for i in shown])
        elif command == "issue create":
            number = len(issues) + 1
            now = datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")
            issue = {"number": number, "url": f"{URL}{number}", "title": options["--title"]}
            issues.append({**issue, "body": stdin, "state": "OPEN", "createdAt": now})
            out = f"{URL}{number}"
        else:
            [issue] = [i for i in issues if i["url"] == args[2]]
            if command == "issue close":
                issue["state"] = "CLOSED"
            out = json.dumps({"state": issue["state"]})
    draft = path.with_suffix(f".{os.getpid()}")
    draft.write_text(json.dumps(state), "utf-8")
    draft.replace(path)
    if fault == "slow-after":
        time.sleep(1)
    print("" if fault else out)
    return 1 if fault else 0


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1]), sys.argv[2:]))
