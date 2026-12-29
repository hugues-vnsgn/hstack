"""The part of gh that benny uses, on a JSON file. It has no network and no login.

`visibility` holds each repository that exists. The URL of an issue says which one it is in.
`threads` holds what `gh api` knows of an issue, by number, `pulls` the pull requests, and `me` the
user who is signed in. A fault such as 403 is GitHub's own answer.
"""

import json
import os
import signal
import sys
import time
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

BODY_CHARS = 65_536


def api(state: dict[str, Any], path: str, stdin: str) -> tuple[str, str]:
    """What GitHub answers, and what gh prints to stderr."""
    if path == "user":
        return json.dumps({"login": state["me"]}), ""
    place, _, query = path.partition("?")
    _, owner, name, _, number, *rest = place.split("/")
    thread = state["threads"].get(number)
    if not thread or f"{owner}/{name}" != "acme/shop":
        return "", "gh: Not Found (HTTP 404)"
    if not rest:
        return json.dumps({k: v for k, v in thread.items() if k != "comments"}), ""
    if stdin:
        url = f"{thread['html_url']}#issuecomment-{len(thread['comments']) + 1}"
        comment = {
            "body": json.loads(stdin)["body"],
            "html_url": url,
            "author_association": "OWNER",
            "user": {"login": state["me"], "type": "User"},
        }
        thread["comments"].append(comment)
        return json.dumps(comment), ""
    size, page = (int(part.partition("=")[2]) for part in query.split("&"))
    return json.dumps(thread["comments"][(page - 1) * size : page * size]), ""


def main(root: Path, args: list[str]) -> int:
    path = root / "gh.json"
    state: dict[str, Any] = json.loads(path.read_text("utf-8"))
    stdin = sys.stdin.read()
    options = {args[i]: args[i + 1] for i in range(len(args) - 1) if args[i].startswith("--")}
    command = " ".join(args[:2])
    if args[0] == "api":
        reads = "api comments" if "/comments" in args[1] else "api read"
        command = "api post" if "--method" in args else reads
    with (root / "gh.jsonl").open("a", encoding="utf-8") as log:
        entry = {"argv": args, "stdin": stdin, "env": dict(os.environ), "cwd": os.getcwd()}
        log.write(json.dumps(entry) + "\n")
    faults = state["faults"].get(command) or []
    fault = faults.pop(0) if faults else state["always"].get(command, "")
    issues: list[dict[str, Any]] = state["issues"]
    named = command == "repo view" and not args[2].startswith("--")
    repo = options.get("--repo") or (args[2] if named else "")
    pages = f"https://github.com/{repo}/issues/"
    here = [i for i in issues if i["url"].startswith(pages)]
    out = error = ""
    if repo and repo not in state["visibility"]:
        fault, error = "fail", f"Could not resolve to a Repository with the name '{repo}'."
    elif command == "issue create" and len(stdin) > BODY_CHARS:
        fault, error = "fail", f"Body is too long (maximum is {BODY_CHARS} characters)"
    if not fault or fault.endswith("-after"):
        if args[0] == "api":
            out, error = api(state, args[1], stdin)
        elif command == "repo view" and not repo:
            shown = state["visibility"]["acme/shop"]
            url = f"https://{state['host']}/acme/shop"
            out = json.dumps({"nameWithOwner": "acme/shop", "visibility": shown, "url": url})
        elif command == "pr list":
            merged = options["--state"] == "merged"
            out = json.dumps([p for p in state["pulls"] if bool(p["mergedAt"]) == merged])
        elif command == "repo view":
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
    if fault == "kill-after":
        os.kill(os.getppid(), signal.SIGKILL)  # The benny.py that waits for this answer.
    if fault == "slow-after":
        time.sleep(1)
    if fault == "slow-3-after":  # Only slow. The answer is good.
        time.sleep(3)
        fault = ""
    if fault[:3].isdecimal():
        error = f"gh: Refused (HTTP {fault[:3]})"
    print("" if fault else out)
    print(error, file=sys.stderr)
    return 1 if fault or error else 0


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1]), sys.argv[2:]))
