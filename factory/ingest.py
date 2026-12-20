import contextlib
import os
import re
import tempfile
import unicodedata
from pathlib import Path

from factory.clone import read_origin_url
from factory.config import (
    SLUG,
    ConfigError,
    default_hstack_home,
    parse_work_item_spec_bytes,
    resolve_repo_config,
)
from factory.safe_output import fetch_github_issue, parse_github_repo, read_forge_token
from factory.types import (
    GITHUB_LOGIN,
    GitHubIssue,
    IngestResult,
    IngestStatus,
    RepoConfig,
    parse_github_issue_url,
)

MAX_BODY_BYTES = 64 * 1024
MAX_TITLE_SLUG_LEN = 60

_ALLOWED_C0 = frozenset({"\t", "\n", "\r"})
_LINE_BREAKS = frozenset({"\n", "\r", "\x85", "\u2028", "\u2029"})
_NON_ALNUM = re.compile(r"[^a-z0-9]+")


class IngestError(RuntimeError):
    pass


def issue_slug(issue_number: int, title: str) -> str:
    if isinstance(issue_number, bool) or issue_number < 1:
        raise IngestError(f"issue number must be a positive integer, got {issue_number!r}")
    ascii_title = unicodedata.normalize("NFKD", title).encode("ascii", "ignore").decode("ascii")
    collapsed = _NON_ALNUM.sub("-", ascii_title.lower()).strip("-")
    trimmed = collapsed[:MAX_TITLE_SLUG_LEN].rstrip("-") or "issue"
    work_item_id = f"gh-{issue_number}-{trimmed}"
    if not SLUG.fullmatch(work_item_id):
        raise IngestError(f"derived work item id {work_item_id!r} is not a valid slug")
    return work_item_id


def validate_issue(issue: GitHubIssue, repo_cfg: RepoConfig, owner_repo: str) -> None:
    if issue.is_pull_request:
        raise IngestError(f"#{issue.number} is a pull request, not an issue")
    parsed_url = parse_github_issue_url(issue.html_url)
    if (
        parsed_url is None
        or parsed_url[0].lower() != owner_repo.lower()
        or parsed_url[1] != issue.number
    ):
        raise IngestError(
            f"issue #{issue.number} html_url {issue.html_url!r} does not match "
            f"{owner_repo}#{issue.number}"
        )
    trusted = {login.lower() for login in repo_cfg.trusted_authors}
    if not GITHUB_LOGIN.fullmatch(issue.author_login) or issue.author_login.lower() not in trusted:
        raise IngestError(
            f"issue #{issue.number} author {issue.author_login!r} is not in trusted_authors"
        )
    if issue.state != "open":
        raise IngestError(f"issue #{issue.number} state is {issue.state!r}, expected 'open'")
    bad_title_c0 = _first_disallowed_c0(issue.title)
    if bad_title_c0 is not None:
        raise IngestError(_c0_error(issue.number, "title", bad_title_c0))
    if not issue.title.strip():
        raise IngestError(f"issue #{issue.number} title is empty")
    if any(ch in _LINE_BREAKS for ch in issue.title):
        raise IngestError(f"issue #{issue.number} title must be a single line")
    try:
        issue.title.encode("utf-8")
    except UnicodeEncodeError as exc:
        raise IngestError(f"issue #{issue.number} title is not valid UTF-8: {exc}") from exc
    if not issue.body.strip():
        raise IngestError(f"issue #{issue.number} body is empty")
    try:
        body_bytes = len(issue.body.encode("utf-8"))
    except UnicodeEncodeError as exc:
        raise IngestError(f"issue #{issue.number} body is not valid UTF-8: {exc}") from exc
    if body_bytes > MAX_BODY_BYTES:
        raise IngestError(
            f"issue #{issue.number} body is {body_bytes} UTF-8 bytes, "
            f"exceeding the {MAX_BODY_BYTES} byte limit"
        )
    bad_body_c0 = _first_disallowed_c0(issue.body)
    if bad_body_c0 is not None:
        raise IngestError(_c0_error(issue.number, "body", bad_body_c0))


def render_issue_spec(
    issue: GitHubIssue, repo_cfg: RepoConfig, owner_repo: str
) -> tuple[str, bytes]:
    validate_issue(issue, repo_cfg, owner_repo)
    work_item_id = issue_slug(issue.number, issue.title)
    frontmatter = "\n".join(
        [
            "---",
            f"id: {work_item_id}",
            f"repo: {repo_cfg.repo_id}",
            f"title: {_format_title(issue.title)}",
            f"base_branch: {repo_cfg.default_base_branch}",
            f"source: {issue.html_url}",
            "---",
        ]
    )
    content = f"{frontmatter}\n{issue.body}".encode()
    try:
        parsed = parse_work_item_spec_bytes(
            content, Path(f"{work_item_id}.md"), repo_cfg.default_base_branch
        )
    except ConfigError as exc:
        raise IngestError(
            f"issue #{issue.number} title cannot round-trip through the frontmatter parser: {exc}"
        ) from exc
    if (
        parsed.work_item_id != work_item_id
        or parsed.repo_id != repo_cfg.repo_id
        or parsed.title != issue.title
        or parsed.base_branch != repo_cfg.default_base_branch
        or parsed.source != issue.html_url
        or parsed.body != issue.body
    ):
        raise IngestError(
            f"issue #{issue.number} did not round-trip identically through the frontmatter parser"
        )
    return work_item_id, content


def write_spec_file(spec_path: Path, content: bytes, *, refresh: bool) -> IngestStatus:
    specs_dir = spec_path.parent
    if specs_dir.is_symlink():
        raise IngestError(f"specs directory {specs_dir} is a symlink; refusing to follow it")
    if specs_dir.exists() and not specs_dir.is_dir():
        raise IngestError(f"specs path {specs_dir} is not a directory")
    if spec_path.is_symlink():
        raise IngestError(f"spec {spec_path} is a symlink; refusing to follow it")
    if spec_path.exists():
        if not spec_path.is_file():
            raise IngestError(f"spec {spec_path} is not a regular file")
        existing = spec_path.read_bytes()
        if existing == content:
            return "unchanged"
        if not refresh:
            raise IngestError(
                f"spec {spec_path} already exists with different contents; "
                "pass --refresh to overwrite"
            )
    specs_dir.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(prefix=f".{spec_path.name}.", suffix=".tmp", dir=specs_dir)
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(content)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(tmp_path, spec_path)
    finally:
        with contextlib.suppress(FileNotFoundError):
            tmp_path.unlink()
    return "written"


def ingest_github_issue(
    repo_id: str,
    issue_number: int,
    *,
    refresh: bool = False,
    hstack_home: Path | None = None,
    gh_bin: str = "gh",
) -> IngestResult:
    if isinstance(issue_number, bool) or issue_number < 1:
        raise IngestError(f"issue number must be a positive integer, got {issue_number!r}")
    home = (hstack_home or default_hstack_home()).expanduser().resolve()
    repo_cfg = resolve_repo_config(repo_id, home)
    origin_url = read_origin_url(repo_cfg.repo_path, toolchain_path=repo_cfg.toolchain_path)
    owner_repo = parse_github_repo(origin_url)
    token = read_forge_token(
        repo_cfg.forge_account, gh_bin=gh_bin, toolchain_path=repo_cfg.toolchain_path
    )
    issue = fetch_github_issue(
        owner_repo,
        issue_number,
        token,
        gh_bin=gh_bin,
        toolchain_path=repo_cfg.toolchain_path,
    )
    work_item_id, content = render_issue_spec(issue, repo_cfg, owner_repo)
    spec_path = home / "specs" / f"{work_item_id}.md"
    status = write_spec_file(spec_path, content, refresh=refresh)
    return IngestResult(
        spec_path=spec_path,
        work_item_id=work_item_id,
        status=status,
        issue=issue,
    )


def _format_title(title: str) -> str:
    if (
        title == title.strip()
        and title[0] not in "'\""
        and title[-1] not in "'\""
        and '"' not in title
        and "\\" not in title
        and "\t" not in title
    ):
        return title
    escaped = title.replace("\\", "\\\\").replace('"', '\\"').replace("\t", "\\t")
    return f'"{escaped}"'


def _first_disallowed_c0(text: str) -> str | None:
    for ch in text:
        if ord(ch) < 0x20 and ch not in _ALLOWED_C0:
            return ch
    return None


def _c0_error(number: int, field: str, ch: str) -> str:
    if ch == "\x00":
        return f"issue #{number} {field} contains a NUL byte"
    return f"issue #{number} {field} contains C0 control character U+{ord(ch):04X}"
