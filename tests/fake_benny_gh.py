"""The part of gh that benny uses, on a JSON file. It has no network and no login.

`visibility` holds each repository that exists. The URL of an issue says which one it is in.
"""

import json
import os
import sys
import time
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

BODY_CHARS = 65_536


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
    repo = options.get("--repo") or (args[2] if command == "repo view" else "")
    pages = f"https://github.com/{repo}/issues/"
    here = [i for i in issues if i["url"].startswith(pages)]
    out = error = ""
    if repo and repo not in state["visibility"]:
        fault, error = "fail", f"Could not resolve to a Repository with the name '{repo}'."
    elif command == "issue create" and len(stdin) > BODY_CHARS:
        fault, error = "fail", f"Body is too long (maximum is {BODY_CHARS} characters)"
    if not fault or fault.endswith("-after"):
        if command == "repo view":
            out = json.dumps({"visibility": state["visibility"][repo]})
        elif command == "issue list":
            wanted = [i for i in here if options["--state"] == "all" or i["state"] == "OPEN"]
            shown = wanted[::-1][: int(options["--limit"])]
            out = json.dumps([{key: i[key] for key in options["--json"].split(",")} for i in shown])
        elif command == "issue create":
            url = f"{pages}{len(here) + 1}"
            now = datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")
            issue = {"number": len(here) + 1, "url": url, "title": options["--title"]}
            issues.append({**issue, "body": stdin, "state": "OPEN", "createdAt": now})
            out = url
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
    print(error, file=sys.stderr)
    return 1 if fault else 0


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1]), sys.argv[2:]))
