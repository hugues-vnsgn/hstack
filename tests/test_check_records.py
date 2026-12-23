"""Run check_records.py as an agent does: a subprocess on real files and a real git repository."""

import re
import subprocess
import sys
import textwrap
from collections.abc import Callable
from pathlib import Path

import pytest

MODE = Path(__file__).resolve().parent.parent / "plugin/skills/hugues-mode"
SCRIPT = MODE / "scripts/check_records.py"
PLAYBOOKS = MODE / "playbooks"
FEATURE = PLAYBOOKS / "feature.md"
WHOLE_STEP = re.compile(r"(?m)^[0-9]+\. .+(?:\n(?:[ \t].*)?)*")
SHA = "0123456789abcdef0123456789abcdef01234567"
FILE = "".join(f"line {number}\n" for number in range(1, 21))


def git(repo: Path, *args: str) -> str:
    identity = ["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]
    done = subprocess.run(
        ["git", "-C", repo, *identity, *args], check=True, capture_output=True, text=True
    )
    return done.stdout.strip()


def commit(repo: Path, name: str, content: str) -> str:
    (repo / name).write_text(content, encoding="utf-8")
    git(repo, "add", name)
    git(repo, "commit", "-qm", f"change {name}")
    return git(repo, "rev-parse", "HEAD")


@pytest.fixture
def repo(tmp_path: Path) -> Path:
    """Trunk has one commit, and `work` is checked out on it."""
    path = tmp_path / "repo"
    path.mkdir()
    git(path, "init", "-q", "-b", "main")
    commit(path, "app.py", FILE)
    git(path, "checkout", "-qb", "work")
    return path


@pytest.fixture
def folder(tmp_path: Path) -> Path:
    path = tmp_path / "run"
    path.mkdir()
    (path / "a.log").write_text("ran\n", encoding="utf-8")
    (path / "b.log").write_text("ran\n", encoding="utf-8")
    checklist(path, "- [x] 1. Trace it. evidence: a.log")
    return path


def checklist(folder: Path, *lines: str) -> None:
    (folder / "checklist.md").write_text("\n".join(["# Run", *lines, ""]), encoding="utf-8")


def verdict(
    folder: Path, number: int = 1, sha: str = SHA, word: str = "PASS", header: str | None = None
) -> None:
    if header is None:
        header = (
            f"Verdict: {word}\nCommit: {sha}\nBuilder: Acme one\nReviewer: Other two\nhStack: 1.2.3"
        )
    (folder / f"verdict-{number}.md").write_text(f"{header}\n\nNotes.\n", encoding="utf-8")


def run(folder: Path, *args: str | Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, SCRIPT, folder, *args], capture_output=True, text=True, encoding="utf-8"
    )


def accepted(folder: Path, *args: str | Path) -> str:
    done = run(folder, *args)
    assert (done.returncode, done.stderr) == (0, ""), done.stdout + done.stderr
    assert len(done.stdout.splitlines()) == 1
    return done.stdout


def refused(folder: Path, *args: str | Path) -> list[str]:
    """Each problem without its folder: `<file name>:<line>: <problem>`."""
    done = run(folder, *args)
    assert (done.returncode, done.stderr) == (1, ""), done.stdout + done.stderr
    lines = done.stdout.splitlines()
    assert all(line.startswith(str(folder)) for line in lines)
    return [line[len(str(folder)) + 1 :] for line in lines]


def places(problems: list[str]) -> list[str]:
    return [":".join(problem.split(":")[:2]) for problem in problems]


def test_a_good_pair_passes_with_one_summary_line(folder: Path, repo: Path) -> None:
    head = commit(repo, "app.py", FILE + "new\n")
    checklist(
        folder,
        f"- [x] 1. Trace it. evidence: a.log, {folder / 'b.log'}, {head[:9]}",
        "- [-] 2. Design it. skip: one line changes",
        "- [ ] 3. Open the PR.",
    )
    verdict(folder, sha=head, word="PASS+NOTES")
    summary = accepted(folder, "--repo", repo, "--head", head)
    assert "1 done, 1 skipped, 1 open" in summary
    assert "verdicts 1" in summary


def test_an_item_may_run_over_several_lines(folder: Path) -> None:
    checklist(
        folder,
        "- [x] 1. Audit it. Record the size.",
        "",
        "   | Check | Passes when |",
        "   |---|---|",
        "   | Clean | It prints nothing. |",
        "",
        "   - **First.** Look.",
        "   evidence: a.log,",
        "   b.log",
        "- [-] 2. Fix it.",
        "  skip: nothing",
        "  was broken",
        "",
        "Closing words that belong to no step.",
    )
    assert "1 done, 1 skipped, 0 open" in accepted(folder, "--final")


def test_a_nested_checkbox_is_text_of_its_step(folder: Path) -> None:
    checklist(
        folder,
        "- [x] 1. Write the checkpoint as todo items:",
        "  - [x] Blocking first steps. n/a: one file",
        "\t- [ ] 2. Independent workstreams.",
        "  evidence: a.log",
        "- [x] 2. Build it. evidence: b.log",
    )
    assert "2 done, 0 skipped, 0 open" in accepted(folder, "--final")


@pytest.mark.parametrize("fence", ["```", "~~~~"])
def test_a_code_block_at_the_left_margin_is_text(folder: Path, fence: str) -> None:
    block = [f"{fence}markdown", "- [ ] 1. Example", "1. Example", "7. Example", fence]
    playbook = folder / "playbook.md"
    playbook.write_text("\n".join(["1. Explain.", *block, "2. Build.", "", *block]), "utf-8")
    checklist(
        folder,
        "- [x] 1. Explain.",
        *block,
        "evidence: a.log",
        "- [x] 2. Build. evidence: b.log",
        *block,
    )
    assert "2 done, 0 skipped, 0 open" in accepted(folder, "--final", "--playbook", playbook)


def test_a_code_block_without_an_end_hides_no_step(folder: Path) -> None:
    checklist(folder, "- [x] 1. Trace it. evidence: a.log", "```", "- [x] 2. Fix it.")
    assert places(refused(folder)) == ["checklist.md:4"]


def test_a_section_after_the_steps_ends_no_step(folder: Path) -> None:
    checklist(folder, "- [x] 1. Trace it.", "", "## Notes", "", "Its evidence: a.log")
    assert places(refused(folder)) == ["checklist.md:2"]


def test_a_script_that_ticks_every_box_is_refused_on_every_line(folder: Path) -> None:
    checklist(folder, *(f"- [ ] {number}. Step." for number in range(1, 5)))
    path = folder / "checklist.md"
    path.write_text(path.read_text(encoding="utf-8").replace("[ ]", "[x]"), encoding="utf-8")
    assert places(refused(folder)) == [f"checklist.md:{line}" for line in range(2, 6)]


@pytest.mark.parametrize(
    "item",
    [
        "- [x] 1. Trace it.",
        "- [x] 1. Trace it. evidence:",
        "- [x] 1. Trace it. evidence: ,",
        "- [x] 1. Trace it. skip: not needed",
        "- [x] 1. Trace it. evidence: a.log skip: not needed",
        "- [x] 1. Trace it. evidence: <path or commit>",
        "- [x] 1. Trace it. evidence: a\0b.log",
        "- [-] 1. Trace it.",
        "- [-] 1. Trace it. skip:",
        "- [-] 1. Trace it. skip: <reason>",
        "- [-] 1. End a skipped step with `skip:` or skip: `<reason>`.",
        "- [-] 1. Trace it. evidence: a.log",
        "- [X] 1. Trace it. evidence: a.log",
        "- [done] 1. Trace it. evidence: a.log",
        "- [] 1. Trace it.",
        "- [x] Trace it. evidence: a.log",
        "- [x] 2. Trace it. evidence: a.log",
    ],
)
def test_a_step_with_a_wrong_mark_ending_or_number_is_refused(folder: Path, item: str) -> None:
    checklist(folder, item)
    assert places(refused(folder)) == ["checklist.md:2"]


def test_a_step_may_speak_of_skip_and_evidence(folder: Path) -> None:
    checklist(
        folder,
        "- [x] 1. Check that a skipped step ends with skip: <reason>. evidence: a.log",
        "- [-] 2. Check that a done step ends with evidence: <path>. skip: none is done",
    )
    accepted(folder)


@pytest.mark.parametrize(
    ("mark", "step", "own"),
    [
        ("x", "Run it.\n\n   Write evidence: a.log", "evidence: a.log"),
        ("x", "Run it. Write evidence:a.log", "evidence: a.log"),
        ("-", "Run it.\n\n   Write skip: when it did not run", "skip: no device"),
        ("-", "Run it. skip: when it did not run", "skip: no device"),
    ],
)
def test_the_words_of_a_playbook_step_are_not_its_ending(
    folder: Path, mark: str, step: str, own: str
) -> None:
    playbook = folder / "playbook.md"
    playbook.write_text(f"1. {step}\n", encoding="utf-8")
    checklist(folder, f"- [{mark}] 1. {step}")
    assert places(refused(folder, "--playbook", playbook)) == ["checklist.md:2"]
    checklist(folder, f"- [{mark}] 1. {step} {own}")
    accepted(folder, "--playbook", playbook)


@pytest.mark.parametrize("numbers", [[1, 3, 4], [1, 1, 2], [1, 2, 2]])
def test_a_gap_or_repeat_in_the_numbers_is_refused_once(folder: Path, numbers: list[int]) -> None:
    checklist(folder, *(f"- [ ] {number}. Step." for number in numbers))
    assert len(refused(folder)) == 1


def test_a_checklist_that_is_missing_or_has_no_step_is_refused(folder: Path) -> None:
    checklist(folder)
    assert places(refused(folder)) == ["checklist.md:1"]
    (folder / "checklist.md").unlink()
    assert places(refused(folder)) == ["checklist.md:1"]


def test_evidence_must_exist_and_hold_something(folder: Path) -> None:
    (folder / "empty.log").touch()
    (folder / "runs").mkdir()
    prose = "looked at it and it was fine " * 20
    checklist(folder, f"- [x] 1. Trace it. evidence: a.log, gone.log, empty.log, runs, {prose}")
    problems = refused(folder)
    assert places(problems) == ["checklist.md:2"] * 4
    for name, problem in zip(["gone.log", "empty.log", "runs", "looked"], problems, strict=True):
        assert name in problem
    (folder / "runs/one.log").touch()
    checklist(folder, "- [x] 1. Trace it. evidence: runs")
    accepted(folder)


@pytest.mark.parametrize("pointer", ["checklist.md", "sub/../checklist.md", ".", "..", "{folder}"])
def test_a_record_is_not_its_own_evidence(folder: Path, pointer: str) -> None:
    (folder / "sub").mkdir()
    (folder / "sub/one.log").touch()
    verdict(folder)
    checklist(folder, "- [x] 1. Trace it. evidence: verdict-1.md, sub")
    accepted(folder)
    checklist(folder, f"- [x] 1. Trace it. evidence: a.log, {pointer.format(folder=folder)}")
    assert places(refused(folder)) == ["checklist.md:2"]


def test_a_commit_counts_only_when_the_repository_holds_it(folder: Path, repo: Path) -> None:
    checklist(folder, f"- [x] 1. Build it. evidence: {git(repo, 'rev-parse', 'HEAD')}")
    accepted(folder, "--repo", repo)
    assert "--repo" in refused(folder)[0]
    checklist(folder, f"- [x] 1. Build it. evidence: {SHA}")
    assert SHA in refused(folder, "--repo", repo)[0]


def test_final_refuses_each_open_step(folder: Path) -> None:
    checklist(folder, "- [ ] 1. Trace it.", "- [x] 2. Fix it. evidence: a.log", "- [ ] 3. Ship it.")
    accepted(folder)
    assert places(refused(folder, "--final")) == ["checklist.md:2", "checklist.md:4"]


def whole_steps(playbook: Path) -> list[str]:
    return [step.rstrip() for step in WHOLE_STEP.findall(playbook.read_text(encoding="utf-8"))]


def rewrapped(step: str) -> str:
    """The step as an agent may lay it out: other breaks, other indentation, ticked list items."""
    lines = []
    for line in step.split("\n"):
        text = re.sub(r"^(\s+[-*]) ", r"\1 [x] ", line).strip()
        lines += textwrap.wrap(text, 60, break_long_words=False, break_on_hyphens=False)
    return "\n      ".join(lines)


def without_a_middle_sentence(step: str) -> str:
    sentences = re.split(r"(?<=[.?!])(\s+)", step)
    middle = len(sentences) // 4 * 2
    return "".join(sentences[:middle] + sentences[middle + 2 :]) if len(sentences) >= 5 else step


def with_a_changed_word(step: str) -> str:
    words = re.split(r"(\s+)", step)
    words[(len(words) + 1) // 4 * 2] = "CHANGED"
    return "".join(words)


def without_the_last_line(step: str) -> str:
    """A step of one line loses its last word instead."""
    return step.rpartition("\n")[0].rstrip() or step.rpartition(" ")[0]


def feature(**changed: str) -> list[str]:
    steps = whole_steps(FEATURE)
    items = {f"s{n}": f"- [x] {step} evidence: a.log" for n, step in enumerate(steps, 1)}
    return list((items | changed).values())


SHIPPED = pytest.mark.parametrize(
    "playbook",
    [path for path in sorted(PLAYBOOKS.glob("*.md")) if whole_steps(path)],
    ids=lambda path: path.stem,
)


@SHIPPED
def test_the_copied_steps_of_a_shipped_playbook_pass(folder: Path, playbook: Path) -> None:
    checklist(folder, *(f"- [x] {step} evidence: a.log" for step in whole_steps(playbook)))
    accepted(folder, "--final", "--playbook", playbook)


@SHIPPED
def test_a_whole_copy_with_another_layout_passes(folder: Path, playbook: Path) -> None:
    own = "My own words.\n  evidence: a.log"
    checklist(folder, *(f"- [x] {rewrapped(step)} {own}" for step in whole_steps(playbook)))
    accepted(folder, "--final", "--playbook", playbook)


@SHIPPED
@pytest.mark.parametrize(
    "damage", [without_a_middle_sentence, with_a_changed_word, without_the_last_line]
)
def test_each_shipped_step_that_is_cut_or_changed_is_refused(
    folder: Path, playbook: Path, damage: Callable[[str], str]
) -> None:
    steps = whole_steps(playbook)
    copies = [damage(step) for step in steps]
    damaged = [n for n, step in enumerate(steps) if copies[n] != step]
    checklist(folder, *(f"- [x] {copy} evidence: a.log" for copy in copies))
    problems = refused(folder, "--playbook", playbook)
    assert [re.findall(r": step ([0-9]+) ", problem) for problem in problems] == [
        [str(n + 1)] for n in damaged
    ]


def test_a_refused_step_shows_where_it_first_differs(folder: Path) -> None:
    playbook = folder / "playbook.md"
    playbook.write_text("1. Run it. Read the whole log.\n   Then stop.\n", encoding="utf-8")
    for copied, before, wanted, found in [
        ("Run it.", "Run it.", "Read the whole log. Then stop.", "evidence: a.log"),
        ("Run it. Read the log. Then stop.", "Read the", "whole log. Then stop.", "log. Then"),
        ("Do it.", "at its start", "Run it. Read the whole log.", "Do it. evidence: a.log"),
    ]:
        checklist(folder, f"- [x] 1. {copied} evidence: a.log")
        [problem] = refused(folder, "--playbook", playbook)
        assert problem.startswith("checklist.md:2: step 1 ")
        assert all(words in problem for words in (before, wanted, found)), problem
        assert "Copy the whole step" in problem
    checklist(folder, "- [ ] 1. Run it.")
    assert "Read the whole log." in refused(folder, "--playbook", playbook)[0]


def test_a_playbook_may_hold_boxes_in_a_step(folder: Path) -> None:
    playbook = folder / "playbook.md"
    playbook.write_text("1. List them:\n   - [ ] First.\n   - [ ] Second.\n", encoding="utf-8")
    checklist(folder, "- [x] 1. List them:\n   - [x] First.\n   - Second. evidence: a.log")
    accepted(folder, "--final", "--playbook", playbook)
    checklist(folder, "- [x] 1. List them:\n   - [x] First.\n   evidence: a.log")
    assert places(refused(folder, "--playbook", playbook)) == ["checklist.md:2"]


def test_extra_steps_after_the_playbook_pass(folder: Path) -> None:
    checklist(folder, *feature(), "- [ ] 9. Tell the owner.")
    accepted(folder, "--playbook", FEATURE)


def test_a_reworded_or_missing_playbook_step_is_refused(folder: Path) -> None:
    checklist(folder, *feature(s2="- [x] 2. Think about it. evidence: a.log")[:-1])
    accepted(folder)
    problems = refused(folder, "--playbook", FEATURE)
    assert sorted(places(problems)) == ["checklist.md:14", "checklist.md:3"]
    assert any("`architect` for the shape" in problem for problem in problems)
    assert any("Run **Opening a PR**" in problem for problem in problems)


def test_a_skip_is_refused_only_where_the_playbook_forbids_it(folder: Path) -> None:
    fourth = whole_steps(FEATURE)[3]
    checklist(
        folder,
        *feature(
            s2="- [-] 2. `architect` for the shape. skip: one file",
            s4=f"- [-] {fourth} skip: small change",
        ),
    )
    assert places(refused(folder, "--playbook", FEATURE)) == ["checklist.md:9"]


GOOD = [f"Commit: {SHA}", "Builder: Acme one", "Reviewer: Other two", "hStack: 1.2.3"]


@pytest.mark.parametrize(
    ("header", "place"),
    [
        (GOOD, 1),
        (["Verdict: PASS", *GOOD[:3]], 1),
        (["Verdict: PASS", GOOD[1], GOOD[0], *GOOD[2:]], 1),
        (["Verdict: PASS", "Date: today", *GOOD], 1),
        (["Verdict: PASS", "Verdict: FAIL", *GOOD], 1),
        (["# Review", "Verdict: PASS", *GOOD], 1),
        (["Verdict:", *GOOD], 1),
        (["Verdict: LGTM", *GOOD], 1),
        (["Verdict: PASS", "Commit: 0123456", *GOOD[1:]], 2),
        (["Verdict: PASS", GOOD[0], "Builder: ", *GOOD[2:]], 3),
        (["Verdict: PASS", *GOOD[:3], "hStack:"], 5),
    ],
)
def test_a_verdict_with_a_wrong_header_is_refused(
    folder: Path, header: list[str], place: int
) -> None:
    verdict(folder)
    accepted(folder)
    verdict(folder, header="\n".join(header))
    assert places(refused(folder)) == [f"verdict-1.md:{place}"]


def test_head_needs_a_passing_verdict_for_that_commit(folder: Path, repo: Path) -> None:
    first = commit(repo, "app.py", FILE + "new\n")
    head = commit(repo, "app.py", FILE + "newer\n")
    against = ("--repo", repo, "--head", head)
    assert len(refused(folder, *against)) == 1
    verdict(folder, 1, first)
    verdict(folder, 2, head, "FAIL")
    assert len(refused(folder, *against)) == 1
    verdict(folder, 3, head)
    accepted(folder, *against)


def test_the_verdict_with_the_highest_number_decides(folder: Path, repo: Path) -> None:
    older = commit(repo, "app.py", FILE + "new\n")
    head = commit(repo, "app.py", FILE + "newer\n")
    against = ("--repo", repo, "--head", head)
    verdict(folder, 9, head)
    verdict(folder, 10, head, "FAIL")
    assert places(refused(folder, *against)) == ["verdict-10.md:1"]
    verdict(folder, 11, head)
    accepted(folder, *against)
    verdict(folder, 12, older, "FAIL")
    accepted(folder, *against)


def test_a_newer_fail_follows_the_same_patch_through_a_rebase(folder: Path, repo: Path) -> None:
    reviewed = commit(repo, "app.py", FILE + "new\n")
    head = rebase_onto_new_trunk(repo)
    verdict(folder, 1, head)
    verdict(folder, 2, reviewed, "FAIL")
    assert places(refused(folder, "--repo", repo, "--head", head)) == ["verdict-2.md:1"]


@pytest.mark.parametrize("name", ["verdict-final.md", "verdict-02.md", "verdict-2-again.md"])
def test_a_verdict_file_without_a_plain_number_is_refused(folder: Path, name: str) -> None:
    verdict(folder)
    (folder / "verdict-1.md").rename(folder / name)
    assert places(refused(folder)) == [f"{name}:1"]


def rebase_onto_new_trunk(repo: Path) -> str:
    git(repo, "checkout", "-q", "main")
    commit(repo, "app.py", "earlier line\n" + FILE)
    git(repo, "checkout", "-q", "work")
    git(repo, "rebase", "-q", "main")
    return git(repo, "rev-parse", "HEAD")


def test_a_verdict_follows_the_same_patch_through_a_rebase(folder: Path, repo: Path) -> None:
    verdict(folder, sha=commit(repo, "app.py", FILE + "def f():\n    return 1\n"))
    head = rebase_onto_new_trunk(repo)
    accepted(folder, "--repo", repo, "--head", head)


@pytest.mark.parametrize("end", ["def f():\n    return 2\n", "def f():\n  return 1\n"])
def test_a_verdict_does_not_follow_a_changed_patch(folder: Path, repo: Path, end: str) -> None:
    verdict(folder, sha=commit(repo, "app.py", FILE + "def f():\n    return 1\n"))
    rebase_onto_new_trunk(repo)
    head = commit(repo, "app.py", "earlier line\n" + FILE + end)
    assert len(refused(folder, "--repo", repo, "--head", head)) == 1


def test_two_commits_without_a_patch_of_their_own_do_not_match(folder: Path, repo: Path) -> None:
    git(repo, "checkout", "-q", "main")
    verdict(folder, sha=commit(repo, "app.py", FILE + "one\n"))
    head = commit(repo, "app.py", FILE + "two\n")
    assert len(refused(folder, "--repo", repo, "--head", head)) == 1


def test_the_caller_can_name_the_trunk(folder: Path, repo: Path) -> None:
    git(repo, "branch", "-m", "main", "develop")
    verdict(folder, sha=commit(repo, "app.py", FILE + "new\n"))
    against = ("--repo", repo, "--head", "HEAD")
    accepted(folder, *against)
    git(repo, "commit", "-q", "--amend", "-m", "reworded")
    done = run(folder, *against)
    assert (done.returncode, done.stdout) == (2, "")
    assert "--trunk" in done.stderr
    accepted(folder, *against, "--trunk", "develop")


def land_parent(repo: Path) -> tuple[str, str]:
    """The parent and the child as reviewed. `work` then holds the child alone, on a newer trunk."""
    parent = commit(repo, "parent.py", "parent\n")
    child = commit(repo, "child.py", "child\n")
    git(repo, "checkout", "-q", "main")
    git(repo, "merge", "-q", "--squash", parent)
    git(repo, "commit", "-qm", "parent, squashed")
    commit(repo, "other.py", "another change\n")
    git(repo, "checkout", "-q", "work")
    git(repo, "rebase", "-q", "--onto", "main", parent)
    return parent, child


def test_a_stacked_change_keeps_its_verdict_when_its_parent_lands(folder: Path, repo: Path) -> None:
    parent, child = land_parent(repo)
    verdict(folder, sha=child)
    against = ("--repo", repo, "--head", "HEAD")
    assert "--parent" in refused(folder, *against)[0]
    accepted(folder, *against, "--parent", parent)
    commit(repo, "child.py", "changed child\n")
    assert len(refused(folder, *against, "--parent", parent)) == 1


def test_a_newer_fail_on_the_rebased_child_still_decides(folder: Path, repo: Path) -> None:
    parent, child = land_parent(repo)
    verdict(folder, 1, child)
    verdict(folder, 2, git(repo, "rev-parse", "HEAD"), "FAIL")
    head = rebase_onto_new_trunk(repo)
    problems = refused(folder, "--repo", repo, "--head", head, "--parent", parent)
    assert places(problems) == ["verdict-2.md:1"]


def test_every_problem_is_reported_at_once_and_no_file_changes(folder: Path) -> None:
    checklist(folder, "- [x] 1. Trace it.", "- [-] 3. Fix it.", "- [ ] 4. Ship it.")
    verdict(folder, 1, word="MAYBE")
    verdict(folder, 2, sha="abc")
    before = {path: path.read_bytes() for path in folder.iterdir()}
    assert sorted(places(refused(folder, "--final"))) == [
        "checklist.md:2",
        "checklist.md:3",
        "checklist.md:3",
        "checklist.md:4",
        "verdict-1.md:1",
        "verdict-2.md:2",
    ]
    assert {path: path.read_bytes() for path in folder.iterdir()} == before


def test_a_wrong_call_exits_2(folder: Path, repo: Path) -> None:
    verdict(folder, sha=git(repo, "rev-parse", "HEAD"))
    calls: list[tuple[str | Path, ...]] = [
        (folder / "gone",),
        (folder, "--head", SHA),
        (folder, "--repo", folder),
        (folder, "--repo", repo, "--head", SHA),
        (folder, "--repo", repo, "--head", "HEAD", "--trunk", "gone"),
        (folder, "--repo", repo, "--head", "HEAD", "--parent", "gone"),
        (folder, "--playbook", folder / "gone.md"),
        (folder, "--playbook", PLAYBOOKS / "opening-a-pr.md"),
    ]
    for call in calls:
        done = subprocess.run([sys.executable, SCRIPT, *call], capture_output=True, text=True)
        assert (done.returncode, done.stdout) == (2, ""), call
        assert "usage:" in done.stderr
