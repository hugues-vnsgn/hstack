"""Write the answers of the Python factory to the cases of each area. README.md says how to use it.

    uv run --locked --group dev python tests/parity/oracle.py [area ...]
"""

import contextlib
import dataclasses
import os
import re
import shutil
import subprocess
import sys
import tempfile
import traceback
from collections.abc import Callable, Iterator, Mapping, Sequence
from pathlib import Path
from types import TracebackType
from typing import Any
from unittest import mock

import forms

import factory
from factory import clone, config, drivers, engine, gates, ingest, private_paths, safe_output
from factory.sandbox import build_worker_profile
from factory.store import check_run_id
from factory.types import (
    AllowedBaseFailure,
    BudgetsConfig,
    CommandResult,
    DriversConfig,
    GitHubIssue,
    RepoConfig,
    RunRecord,
    RunState,
    SetupConfig,
    UncheckedRule,
    VerificationConfig,
    VerifierFinding,
    VerifierResult,
    WorkItemSpec,
    github_issue_reference,
)

HERE = Path(__file__).resolve().parent
CASES = HERE / "cases"
ANSWERS = HERE / "answers"
FACTORY = str(Path(factory.__file__).resolve().parent)
# The same on every machine, because the hiding code reads the home and the temporary folder.
ENV = {
    "PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
    "HOME": "/Users/robin",
    "USER": "robin",
    "TMPDIR": "/var/folders/zz/robin/T/",
    "LANG": "en_US.UTF-8",
    "GIT_CONFIG_GLOBAL": "/dev/null",
    "GIT_CONFIG_NOSYSTEM": "1",
}
ROOT = "$ROOT"
GH = "/fake/bin/gh"

_gh_calls: list[dict[str, object]] = []


def _tuples(value: Any) -> Any:
    return tuple(map(_tuples, value)) if isinstance(value, list) else value


def _path_text(path: str) -> str | bytes:
    """Give a file name as bytes if it is not UTF-8."""
    raw = os.fsencode(path)
    return raw if raw.decode("utf-8", "replace").encode() != raw else path


def _without(record: Any, *names: str) -> dict[str, object]:
    return {
        field.name: getattr(record, field.name)
        for field in dataclasses.fields(record)
        if field.name not in names
    }


def _spec(fields: Mapping[str, Any]) -> WorkItemSpec:
    return WorkItemSpec(**{key: _tuples(item) for key, item in fields.items()})


def _run(fields: Mapping[str, Any]) -> RunRecord:
    return RunRecord(**{**fields, "state": RunState(fields["state"])})


def _findings(items: Sequence[Mapping[str, Any]]) -> tuple[VerifierFinding, ...]:
    return tuple(VerifierFinding(**item) for item in items)


def _unchecked(items: Sequence[Mapping[str, Any]]) -> tuple[UncheckedRule, ...]:
    return tuple(UncheckedRule(**item) for item in items)


def _base_failures(items: Sequence[Mapping[str, Any]]) -> tuple[AllowedBaseFailure, ...]:
    return tuple(AllowedBaseFailure(**item) for item in items)


# Configs, specs and hidden test sets.


def _private_spec_text(
    title: str, body: str, work_item_id: str, hstack_home: str, body_starts_at: int
) -> object:
    spec = WorkItemSpec(
        work_item_id, "demo-repo", title, "main", (), body, Path("/specs/x.md"), "0" * 64
    )
    return engine.private_spec_text(spec, Path(hstack_home), body_starts_at=body_starts_at)


def _repo_config(path: str, hstack_home: str | None = None) -> object:
    return config.load_repo_config(Path(path), None if hstack_home is None else Path(hstack_home))


def _resolve_repo_config(repo_id: str, hstack_home: str) -> object:
    return config.resolve_repo_config(repo_id, Path(hstack_home))


def _parse_spec(raw: str | bytes, path: str, default_base_branch: str | None) -> object:
    data = raw.encode() if isinstance(raw, str) else raw
    return config.parse_work_item_spec_bytes(data, Path(path), default_base_branch)


def _spec_and_repo(path: str, hstack_home: str) -> object:
    spec, repo = config.load_spec_and_repo(Path(path), Path(hstack_home))
    return {"spec": spec, "repo_id": repo.repo_id}


def _holdout_set(hstack_home: str, repo_id: str, name: str) -> object:
    return config.load_holdout_set(Path(hstack_home), repo_id, name)


# The Diff Gate.


def _parse_name_status(raw: str | bytes) -> object:
    entries = gates.parse_name_status(raw.encode() if isinstance(raw, str) else raw)
    return [[entry.status, *map(_path_text, entry.touched)] for entry in entries]


def _path_matches(path: str, patterns: Sequence[str]) -> object:
    return {
        "allowed": gates._matches(path, patterns),
        "protected": gates._protected(path, patterns),
    }


def _fast_import(repo: Path, trees: Sequence[Sequence[Mapping[str, Any]]]) -> tuple[str, str]:
    def data(content: str | bytes) -> bytes:
        raw = content.encode() if isinstance(content, str) else content
        return b"data %d\n%s\n" % (len(raw), raw)

    stream = b""
    for tree in trees:
        stream += b"commit refs/heads/main\ncommitter Robin <robin@example.invalid> 0 +0000\n"
        stream += data("change") + b"deleteall\n"
        for entry in tree:
            path = entry["path"].encode() if isinstance(entry["path"], str) else entry["path"]
            quoted = "".join(f"\\{byte:03o}" for byte in path)
            stream += f'M {entry.get("mode", "100644")} inline "{quoted}"\n'.encode()
            stream += data(entry["text"])
    git = ["git", "-C", str(repo)]
    subprocess.run(["git", "init", "-q", "--bare", str(repo)], check=True)
    subprocess.run([*git, "fast-import", "--quiet"], input=stream, check=True)
    found = subprocess.run(
        [*git, "rev-parse", "main~1", "main"], check=True, capture_output=True, text=True
    )
    base, head = found.stdout.split()
    return base, head


def _diff_gate(
    base: Sequence[Mapping[str, Any]],
    head: Sequence[Mapping[str, Any]],
    lockfiles: Sequence[str],
    protected_paths: Sequence[str],
    protected_existing_paths: Sequence[str],
    protected_package_json_keys: Sequence[str],
    allowed_protected_paths: Sequence[str],
    name_status: str | bytes | None = None,
) -> object:
    real = subprocess.run

    def run(argv: Sequence[str], **kwargs: Any) -> Any:
        if name_status is None or "diff" not in argv:
            return real(argv, **kwargs)
        raw = name_status.encode() if isinstance(name_status, str) else name_status
        return subprocess.CompletedProcess(argv, 0, raw, b"")

    with tempfile.TemporaryDirectory() as scratch:
        repo = Path(scratch) / "repo.git"
        base_sha, head_sha = _fast_import(repo, (base, head))
        with mock.patch.object(subprocess, "run", run):
            result = gates.run_diff_gate(
                repo,
                base_sha,
                head_sha,
                VerificationConfig(
                    tier1_commands=(("true",),),
                    protected_paths=tuple(protected_paths),
                    protected_existing_paths=tuple(protected_existing_paths),
                    protected_package_json_keys=tuple(protected_package_json_keys),
                    sandbox_allow=(),
                ),
                SetupConfig(Path("/deps"), tuple(lockfiles), ()),
                tuple(allowed_protected_paths),
            )
    return {
        "passed": result.passed,
        "changed_files": [_path_text(path) for path in result.changed_files],
        "violations": [
            {
                "path": _path_text(item.path),
                "status": item.status,
                "rule": item.rule,
                "detail": item.detail.replace(base_sha, "$BASE").replace(head_sha, "$HEAD"),
            }
            for item in result.violations
        ],
    }


# Tier 1.


def _tier1(
    checkout: str,
    commands: Sequence[Sequence[str]],
    allowed_failures: Sequence[Sequence[str]],
    results: Sequence[Mapping[str, Any]],
) -> object:
    left = list(results)
    ran: list[tuple[str, ...]] = []

    def run(command: tuple[str, ...], *_: object) -> CommandResult:
        ran.append(command)
        return CommandResult(command=command, **left.pop(0))

    verification = VerificationConfig(tuple(map(tuple, commands)), (), (), (), ())
    with mock.patch.object(gates, "run_sandboxed_command", run):
        result = gates.run_tier1(
            Path(checkout),
            verification,
            Path("/opt/tools/bin"),
            60,
            allowed_failures=tuple(map(tuple, allowed_failures)),
        )
    return {"ran": ran, "unused_results": len(left), **_without(result, "command_results")}


# The answers of claude and agy.


def _claude_builder(code: int | None, stdout: str, stderr: str, duration_s: float) -> object:
    result = drivers._classify_claude(code, stdout, stderr, duration_s, Path("/attempt"))
    return _without(result, "artifact_dir")


def _claude_verifier(code: int | None, stdout: str, stderr: str, duration_s: float) -> object:
    run = drivers._Exit(code, stdout, stderr, duration_s)
    result = drivers._classify_claude_review(run, Path("/attempt"))
    return _without(result, "artifact_dir")


def _agy_builder(code: int | None, stdout: str, stderr: str, duration_s: float) -> object:
    result = drivers._classify_agy_builder(code, stdout, stderr, duration_s, Path("/attempt"))
    return _without(result, "artifact_dir")


def _agy_verifier(code: int | None, stdout: str, stderr: str, duration_s: float) -> object:
    result = drivers._classify_agy(code, stdout, stderr, duration_s, Path("/attempt"))
    return _without(result, "artifact_dir")


def _agy_quota(model_id: str, code: int | None, stdout: str) -> object:
    done = drivers._Exit(code, stdout, "", 1.0)
    with mock.patch.object(drivers, "_run_process", lambda *_, **__: done):
        return drivers.check_agy_quota(model_id, binary="agy", env={"TMPDIR": "/tmp"})


def _activity(chunks: Sequence[str | bytes]) -> object:
    """Give the newest activity after each chunk of output has arrived."""
    arrived: list[bytes] = []
    feed = drivers._ActivityFeed(arrived)
    seen: list[str | None] = []
    for chunk in chunks:
        arrived.append(chunk.encode() if isinstance(chunk, str) else chunk)
        seen.append(feed.latest())
    return seen


def _worker_output(stdout: str | bytes, stderr: str | bytes) -> object:
    with tempfile.TemporaryDirectory() as scratch:
        for name, said in (("out", stdout), ("err", stderr)):
            Path(scratch, name).write_bytes(said.encode() if isinstance(said, str) else said)
        done = drivers._run_process(
            ["/bin/sh", "-c", "cat out; cat err >&2"], cwd=Path(scratch), env=ENV, timeout_s=60
        )
    return {"stdout": done.stdout, "stderr": done.stderr}


# GitHub.


@contextlib.contextmanager
def _gh(answers: Sequence[Mapping[str, Any]]) -> Iterator[None]:
    """Answer the next calls of gh, and note each one."""
    left = list(answers)
    real_run, real_which = subprocess.run, shutil.which

    def which(name: str, *args: Any, **kwargs: Any) -> str | None:
        return GH if name == "gh" else real_which(name, *args, **kwargs)

    def run(argv: Sequence[str], **kwargs: Any) -> Any:
        if argv[0] != GH:
            return real_run(argv, **kwargs)
        call: dict[str, object] = {"args": [], "token": kwargs["env"].get("GH_TOKEN")}
        for arg in argv[1:]:
            if arg.startswith("--body-file="):
                body = Path(arg.removeprefix("--body-file="))
                call["body"] = body.read_text(encoding="utf-8")
                arg = f"--body-file=$SCRATCH/{body.name}"
            call["args"] = [*_items(call["args"]), arg]
        _gh_calls.append(call)
        said = left.pop(0)
        if said.get("timed_out"):
            raise subprocess.TimeoutExpired(argv, kwargs["timeout"])
        out, err = (
            text.encode() if isinstance(text, str) else text
            for text in (said.get("stdout", ""), said.get("stderr", ""))
        )
        return subprocess.CompletedProcess(argv, said.get("exit", 0), out, err)

    with (
        mock.patch.object(subprocess, "run", run),
        mock.patch.object(shutil, "which", which),
    ):
        yield


def _items(value: object) -> list[object]:
    return value if isinstance(value, list) else []


def _repo(fields: Mapping[str, Any]) -> RepoConfig:
    """Give a repo config. Only the named fields matter to the code under test."""
    drivers_config = DriversConfig(
        "claude", "claude-opus-5-5", "high", "agy", "gemini-4-neon", "high"
    )
    return RepoConfig(
        **{
            "repo_path": Path("/repo"),
            "toolchain_path": Path("/opt/tools/bin"),
            "forge_account": "octo",
            "drivers": drivers_config,
            "budgets": BudgetsConfig(2, 30, 5.0, 600),
            "setup": SetupConfig(Path("/deps"), (), ()),
            "verification": VerificationConfig((("true",),), (), (), (), ()),
            "trusted_authors": (),
            **{key: _tuples(item) for key, item in fields.items()},
        }
    )


def _forge_token(account: str, gh: Sequence[Mapping[str, Any]]) -> object:
    with _gh(gh):
        return safe_output.read_forge_token(account)


def _find_pr(
    owner_repo: str, branch: str, token: str, gh: Sequence[Mapping[str, Any]]
) -> object:
    with _gh(gh):
        return safe_output.find_pr_for_branch(owner_repo, branch, token)


def _view_pr(
    owner_repo: str, number: int, token: str, gh: Sequence[Mapping[str, Any]]
) -> object:
    with _gh(gh):
        return safe_output.inspect_pr(owner_repo, number, token)


def _create_pr(
    run: Mapping[str, Any],
    repo: Mapping[str, Any],
    sha: str,
    owner_repo: str,
    title: str,
    body: str,
    token: str,
    gh: Sequence[Mapping[str, Any]],
) -> object:
    with _gh(gh):
        return safe_output.open_verified_pr(
            _run(run), _repo(repo), sha, owner_repo, title, body, token
        )


def _merge_pr(
    owner_repo: str, number: int, sha: str, token: str, gh: Sequence[Mapping[str, Any]]
) -> object:
    url = f"https://github.com/{owner_repo}/pull/{number}"
    with _gh(gh):
        return safe_output.execute_pr_merge(owner_repo, number, sha, "hstack/x", url, token)


def _pr_checks(
    owner_repo: str, number: int, token: str, gh: Sequence[Mapping[str, Any]]
) -> object:
    with _gh(gh):
        safe_output.check_pr_checks(owner_repo, number, token)
    return "every check passed"


def _issue(
    owner_repo: str, number: int, token: str, gh: Sequence[Mapping[str, Any]]
) -> object:
    with _gh(gh):
        return safe_output.fetch_github_issue(owner_repo, number, token)


def _render_spec(
    issue: Mapping[str, Any], repo: Mapping[str, Any], owner_repo: str, hstack_home: str
) -> object:
    work_item_id, content = ingest._render_spec(
        GitHubIssue(**issue), _repo(repo), owner_repo, Path(hstack_home)
    )
    return {"work_item_id": work_item_id, "spec": content.decode("utf-8")}


def _write_spec(path: str, content: str, issue_number: int, refresh: bool) -> object:
    spec = Path(path)
    ingest._write_spec(spec, content.encode(), issue_number, refresh=refresh)
    return {item.name: item.read_text(encoding="utf-8") for item in sorted(spec.parent.iterdir())}


# Briefs and pull requests.


def _builder_brief(
    spec: Mapping[str, Any],
    feedback: str | None = None,
    base_failures: Sequence[Mapping[str, Any]] = (),
    refused_tools: Sequence[str] = (),
    read_only_dirs: Sequence[str] = (),
    unfinished: Sequence[Sequence[str]] = (),
) -> object:
    return engine.build_builder_brief(
        _spec(spec),
        feedback=feedback,
        base_failures=_base_failures(base_failures),
        refused_tools=refused_tools,
        read_only_dirs=[Path(folder) for folder in read_only_dirs],
        unfinished=[gates.DiffEntry(status, path, None) for status, path in unfinished],
    )


def _verifier_brief(
    spec: Mapping[str, Any],
    diff: str,
    tier1_summary: str,
    head_sha: str,
    review: Any,
    reads_checkout: bool,
    base_failures: Sequence[Mapping[str, Any]] = (),
    read_only_dirs: Sequence[str] = (),
) -> object:
    return engine.build_verifier_brief(
        _spec(spec),
        diff,
        tier1_summary,
        head_sha,
        base_failures=_base_failures(base_failures),
        review=review,
        reads_checkout=reads_checkout,
        read_only_dirs=[Path(folder) for folder in read_only_dirs],
    )


def _review_feedback(
    run: Mapping[str, Any],
    head: str,
    findings: Sequence[Mapping[str, Any]],
    unchecked: Sequence[Mapping[str, Any]],
    reason: str,
) -> object:
    return engine._review_feedback(
        _run(run), head, _findings(findings), _unchecked(unchecked), reason
    )


def _pr_draft(
    spec: Mapping[str, Any],
    run: Mapping[str, Any],
    tier1_summary: str,
    verdict: Any,
    findings: Sequence[Mapping[str, Any]],
    unchecked: Sequence[Mapping[str, Any]],
    base_failures: Sequence[Mapping[str, Any]],
    holdouts: Mapping[str, str],
    hstack_home: str,
) -> object:
    result = VerifierResult(
        "done",
        verdict,
        _findings(findings),
        "ok",
        1.0,
        (),
        None,
        Path("/attempt"),
        unchecked=_unchecked(unchecked),
    )
    title, body = engine.build_pr_draft(
        _spec(spec),
        _run(run),
        tier1_summary,
        result,
        base_failures=_base_failures(base_failures),
        holdouts=holdouts,
        hstack_home=Path(hstack_home),
    )
    return {"title": title, "body": body}


def _override_pr_draft(
    spec: Mapping[str, Any],
    run: Mapping[str, Any],
    tier1_summary: str,
    reason: str,
    unchecked: Sequence[Mapping[str, Any]],
    base_failures: Sequence[Mapping[str, Any]],
    holdouts: Mapping[str, str],
    hstack_home: str,
) -> object:
    title, body = engine.build_override_pr_draft(
        _spec(spec),
        _run(run),
        tier1_summary,
        reason,
        unchecked=_unchecked(unchecked),
        base_failures=_base_failures(base_failures),
        holdouts=holdouts,
        hstack_home=Path(hstack_home),
    )
    return {"title": title, "body": body}


def _check_draft(run: Mapping[str, Any], title: str, body: str, hstack_home: str) -> object:
    safe_output._check_draft(_run(run), title, body, Path(hstack_home))
    return "may be published"


# The cages.


def _worker_cage(
    cli: Any,
    workspace: str,
    tmp: str,
    home: str,
    binaries: Sequence[str],
    read_files: Sequence[str],
    read_dirs: Sequence[str],
    read_only_workspace: bool,
    uid: int,
) -> object:
    with mock.patch.object(os, "getuid", lambda: uid):
        return build_worker_profile(
            cli,
            workspace_dir=Path(workspace),
            tmp_dir=Path(tmp),
            home_dir=Path(home),
            binaries=[Path(path) for path in binaries],
            read_files=[Path(path) for path in read_files],
            read_dirs=[Path(path) for path in read_dirs],
            read_only_workspace=read_only_workspace,
        )


def _tier1_cage(
    checkout: str, tmp: str, home: str, sandbox_allow: Sequence[Any], user_temp_dir: str
) -> object:
    return gates.build_sandbox_profile(
        Path(checkout),
        Path(tmp),
        tuple(sandbox_allow),
        home_dir=Path(home),
        darwin_temp_dir=Path(user_temp_dir),
    )


CALLS: Mapping[str, Callable[..., object]] = {
    "redact_secrets": lambda text: drivers.redact_secrets(text),
    "redact_command": lambda command: drivers.redact_command(command),
    "hide_private_paths": lambda text, hstack_home=None: private_paths.hide_private_paths(
        text, None if hstack_home is None else Path(hstack_home)
    ),
    "private_spec_text": _private_spec_text,
    "default_hstack_home": lambda: config.default_hstack_home(),
    "load_repo_config": _repo_config,
    "resolve_repo_config": _resolve_repo_config,
    "parse_spec": _parse_spec,
    "load_spec_and_repo": _spec_and_repo,
    "load_holdout_set": _holdout_set,
    "run_id": lambda text: check_run_id(text),
    "commit_id": lambda text: clone._require_sha(text),
    "branch": lambda text: clone.require_branch(text),
    "github_remote": lambda text: safe_output.parse_github_repo(text),
    "github_repo": lambda text: safe_output._require_owner_repo(text),
    "issue_url": lambda text: github_issue_reference(text),
    "parse_name_status": _parse_name_status,
    "path_matches": _path_matches,
    "diff_gate": _diff_gate,
    "failed_test_files": lambda output, checkout: gates.parse_failed_test_files(
        output, Path(checkout)
    ),
    "tier1": _tier1,
    "claude_builder": _claude_builder,
    "claude_verifier": _claude_verifier,
    "agy_builder": _agy_builder,
    "agy_verifier": _agy_verifier,
    "agy_quota": _agy_quota,
    "activity": _activity,
    "worker_output": _worker_output,
    "forge_token": _forge_token,
    "find_pr": _find_pr,
    "view_pr": _view_pr,
    "create_pr": _create_pr,
    "merge_pr": _merge_pr,
    "pr_checks": _pr_checks,
    "issue": _issue,
    "render_spec": _render_spec,
    "write_spec": _write_spec,
    "builder_brief": _builder_brief,
    "verifier_brief": _verifier_brief,
    "review_feedback": _review_feedback,
    "pr_draft": _pr_draft,
    "override_pr_draft": _override_pr_draft,
    "check_draft": _check_draft,
    "worker_cage": _worker_cage,
    "tier1_cage": _tier1_cage,
}


def _swap(value: Any, old: str, new: str) -> Any:
    if isinstance(value, str):
        return value.replace(old, new)
    if isinstance(value, dict):
        return {_swap(key, old, new): _swap(item, old, new) for key, item in value.items()}
    if isinstance(value, list):
        return [_swap(item, old, new) for item in value]
    return value


def _plant(root: Path, tree: Sequence[Mapping[str, Any]]) -> None:
    for entry in tree:
        path = root / entry["path"]
        if entry.get("folder"):
            path.mkdir(parents=True, exist_ok=True)
            continue
        path.parent.mkdir(parents=True, exist_ok=True)
        if "link" in entry:
            path.symlink_to(entry["link"])
        else:
            text = entry["text"]
            path.write_bytes(text.encode() if isinstance(text, str) else text)


def _files(trace: TracebackType | None) -> list[str]:
    """Give the files that an error went through. It was raised in the last one."""
    return [frame.f_code.co_filename for frame, _ in traceback.walk_tb(trace)]


def _in_factory(files: Sequence[str]) -> bool:
    return any(file.startswith(FACTORY) for file in files)


def _refusal(exc: Exception) -> dict[str, str]:
    """Give the class and message. `library` is the end of it that a Python library wrote."""
    message = str(exc)
    refusal = {"class": type(exc).__name__, "message": message}
    inner: BaseException | None = exc
    while inner is not None:
        own = type(inner).__module__.startswith("factory.") or type(inner) is ValueError
        said = str(inner)
        written_here = own and _in_factory(_files(inner.__traceback__)[-1:])
        if not written_here and said and message.endswith(said):
            refusal["library"] = said
        inner = inner.__cause__
    return refusal


def answer(case: Mapping[str, Any]) -> dict[str, Any]:
    """Ask the Python code one case, and give the line for the answers file."""
    _gh_calls.clear()
    call = CALLS[case["call"]]
    with contextlib.ExitStack() as stack:
        root = ""
        if "tree" in case:
            root = str(Path(stack.enter_context(tempfile.TemporaryDirectory())).resolve())
        args, env, tree = (forms.read(case.get(part)) for part in ("with", "env", "tree"))
        if root:
            args, env, tree = (_swap(part, ROOT, root) for part in (args, env, tree))
            _plant(Path(root), tree)
        stack.enter_context(mock.patch.dict(os.environ, ENV | (env or {}), clear=True))
        said: dict[str, object]
        try:
            said = {"ok": call(**args)}
        except Exception as exc:
            files = _files(exc.__traceback__)
            if not _in_factory(files) or files[-1] == __file__:
                raise
            said = {"error": _refusal(exc)}
        if _gh_calls:
            said["gh"] = list(_gh_calls)
        form = forms.write(said)
    if root:
        form = _swap(form, root, ROOT)
    return {"id": case["id"], **forms.shorten(form)}


def answer_area(area: str) -> int:
    ids: set[str] = set()
    written: list[str] = []
    for case in forms.lines(CASES / f"{area}.jsonl"):
        if case["id"] in ids:
            raise ValueError(f"{area}: two cases have the id {case['id']}")
        ids.add(case["id"])
        try:
            written.append(forms.dump(answer(case)) + "\n")
        except Exception as exc:
            exc.add_note(f"case {case['id']} of {area}")
            raise
    ANSWERS.mkdir(exist_ok=True)
    (ANSWERS / f"{area}.jsonl").write_text("".join(written), encoding="ascii")
    return len(ids)


def main(argv: Sequence[str]) -> int:
    areas = list(argv) or sorted(path.stem for path in CASES.glob("*.jsonl"))
    for area in areas:
        if not re.fullmatch(r"[a-z0-9_]+", area) or not (CASES / f"{area}.jsonl").is_file():
            print(f"no cases for the area {area!r}", file=sys.stderr)
            return 2
    for area in areas:
        print(f"{area}\t{answer_area(area)}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
