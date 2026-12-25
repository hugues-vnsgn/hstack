import json
import os
import signal
import subprocess
import sys
from pathlib import Path
from typing import Any

PR_BASE = 42


def main(root: Path, args: list[str]) -> int:
    entry: dict[str, Any] = {"argv": args, "gh_token": os.environ.get("GH_TOKEN")}
    entry["cwd"] = os.getcwd()
    entry["config_env"] = sorted(k for k in ("GH_CONFIG_DIR", "XDG_CONFIG_HOME") if k in os.environ)
    for arg in args:
        if arg.startswith("--body-file="):
            path = arg.split("=", 1)[1]
            entry["body_file"] = path
            entry["body"] = Path(path).read_text(encoding="utf-8")
            entry["body_mode"] = os.stat(path).st_mode & 0o777
    with (root / "gh-calls.jsonl").open("a", encoding="utf-8") as log:
        log.write(json.dumps(entry) + "\n")
    key = " ".join(args[:2])
    step: dict[str, Any] = json.loads((root / "gh-plan.json").read_text()).get(key, {})
    if step.get("kill") == "before":
        kill_parent(root)
        return 1
    if {"stdout", "stderr", "exit"} & step.keys():
        out, err, code = step.get("stdout", ""), step.get("stderr", ""), step.get("exit", 0)
    else:
        out, err, code = act(root, key, args)
    if step.get("kill") == "after":
        kill_parent(root)
    sys.stdout.buffer.write(str(out).encode("utf-8"))
    sys.stderr.write(str(err))
    return int(code)


def kill_parent(root: Path) -> None:
    try:
        pid = int((root / "cp.pid").read_text())
    except (OSError, ValueError):
        return
    if pid == os.getppid():
        os.kill(pid, signal.SIGKILL)


def act(root: Path, key: str, args: list[str]) -> tuple[str, str, int]:
    state_path = root / "gh-state.json"
    state: dict[str, Any] = json.loads(state_path.read_text())
    prs: list[dict[str, Any]] = state["prs"]

    def opt(name: str, default: str = "") -> str:
        prefix = f"--{name}="
        return next((a[len(prefix) :] for a in args if a.startswith(prefix)), default)

    def live(pr: dict[str, Any]) -> dict[str, Any]:
        head = branch_head(state, pr["head"]) if pr["state"] == "OPEN" else pr["oid"]
        return {"number": pr["number"], "url": pr["url"], "state": pr["state"], "headRefOid": head}

    def numbered() -> dict[str, Any] | None:
        return next((pr for pr in prs if str(pr["number"]) == args[2]), None)

    result = ("", f"unknown command {key}\n", 1)
    if key == "pr create":
        oid = branch_head(state, opt("head"))
        if oid is None:
            result = ("", f"no commits on {opt('head')}\n", 1)
        else:
            number = PR_BASE + len(prs)
            url = f"https://github.com/{opt('repo')}/pull/{number}"
            pr = {"number": number, "url": url, "head": opt("head"), "state": "OPEN", "oid": oid}
            prs.append(pr)
            result = (f"{url}\n", "", 0)
    elif key == "pr list":
        wanted = opt("state", "open").upper()
        shown = [live(pr) for pr in prs if pr["head"] == opt("head")]
        result = (json.dumps([pr for pr in shown if wanted in ("ALL", pr["state"])]), "", 0)
    elif key == "pr view":
        found = numbered()
        result = (json.dumps(live(found)), "", 0) if found else ("", "no pull request\n", 1)
    elif key == "pr checks":
        table = "ci\tpass\t1m\thttps://ci.example/1\n"
        checks = json.dumps([{"bucket": "pass", "name": "ci"}])
        result = (checks if opt("json") else table, "", 0)
    elif key == "pr merge":
        found = numbered()
        head = live(found)["headRefOid"] if found else None
        if found is None or found["state"] != "OPEN":
            result = ("", "pull request is not open\n", 1)
        elif head != opt("match-head-commit"):
            result = ("", "head branch was modified\n", 1)
        else:
            found.update(state="MERGED", oid=head)
            result = (f"merged #{found['number']}\n", "", 0)
    elif args[:1] == ["api"] and len(args) == 2:
        issues: dict[str, Any] = state.get("issues", {})
        found_issue = issues.get(args[1])
        result = (
            (json.dumps(found_issue), "", 0)
            if found_issue is not None
            else ("", f"HTTP 404: {args[1]} not found\n", 1)
        )
    state_path.write_text(json.dumps(state))
    return result


def branch_head(state: dict[str, Any], branch: str) -> str | None:
    if state["origin"] is None:
        return None
    ref = f"refs/heads/{branch}"
    argv = [state["git"], "--git-dir", state["origin"], "rev-parse", "--verify", "-q", ref]
    proc = subprocess.run(argv, capture_output=True, text=True, check=False, env={})
    return proc.stdout.strip() or None


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1]), sys.argv[2:]))
