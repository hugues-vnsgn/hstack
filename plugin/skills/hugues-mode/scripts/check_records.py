"""Check the checklist.md and verdict-<n>.md files of one run. It only reads them."""

import argparse
from collections import namedtuple
import os
from pathlib import Path
import re
import subprocess
import sys


HEADER = ['Verdict', 'Commit', 'Builder', 'Reviewer', 'hStack']
PASSING = ['PASS', 'PASS+NOTES']
TRUNKS = ['origin/HEAD', 'origin/main', 'origin/master', 'main', 'master']
ITEM = re.compile(r'\s*[-*+] \[([^\]]*)\](?:\s+|$)(?:([0-9]{1,6})\.(?:\s+|$))?(.*)')
ENDING = re.compile(r'(?<!\S)(evidence|skip):', re.IGNORECASE)
STEP = re.compile(r'([0-9]{1,6})\. (.*)')
SENTENCE = re.compile(r'.*?[.?!](?=[*_`)"\']*(?:\s|$))|.*')
COMMIT = re.compile(r'[0-9a-f]{7,64}')
FULL_SHA = re.compile(r'[0-9a-f]{40}|[0-9a-f]{64}')

Item = namedtuple('Item', 'line mark number text')


def read(path):
    return path.read_text(encoding='utf-8-sig', errors='replace')


def one_line(text):
    return ' '.join(text.split())


def git(repo, *args, data=None):
    return subprocess.run(['git', '-C', repo, *args], input=data, stdout=subprocess.PIPE, check=True).stdout


def ask_git(repo, *args):
    done = subprocess.run(['git', '-C', repo, *args], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    return done.stdout.decode().strip() if done.returncode == 0 else None


def find_commit(repo, name):
    return ask_git(repo, 'rev-parse', '--verify', '--quiet', name + '^{commit}')


def read_items(text):
    items = []
    for line, content in enumerate(text.split('\n'), 1):
        found = ITEM.match(content)
        if found:
            mark, number, step = found.groups()
            items.append(Item(line, mark, int(number) if number else None, step))
        elif items:
            items[-1] = items[-1]._replace(text=items[-1].text + '\n' + content)
    return items


def pointer_problem(pointer, folder, repo):
    path = os.path.join(folder, pointer)
    if os.path.exists(path):
        held = os.listdir(path) if os.path.isdir(path) else os.path.getsize(path)
        return None if held else f'evidence is empty: {pointer}'
    if not COMMIT.fullmatch(pointer):
        return f'evidence is neither an existing path nor a commit: {pointer}'
    if repo is None:
        return f'pass --repo to check commit {pointer}'
    return None if find_commit(repo, pointer) else f'the repository holds no commit {pointer}'


def item_problems(item, folder, repo, final):
    endings = list(ENDING.finditer(item.text))
    kinds = [ending[1].lower() for ending in endings]
    # A step copied whole may hold blank lines, but its ending stops at the first one.
    value = one_line(re.split(r'\n\s*\n', item.text[endings[-1].end():])[0]) if endings else ''
    if item.mark == 'x':
        if 'skip' in kinds:
            return ['a done step has a skip reason, mark it [-] if it did not run']
        pointers = [pointer.strip() for pointer in value.split(',') if pointer.strip()]
        if not pointers:
            return ['done without evidence, end the step with "evidence: <path or commit>"']
        return list(filter(None, (pointer_problem(pointer, folder, repo) for pointer in pointers)))
    if item.mark == '-':
        if kinds[-1:] == ['skip'] and value:
            return []
        return ['skipped without a reason, end the step with "skip: <reason>"']
    if item.mark == ' ':
        return ['the step is still open'] if final else []
    return [f'unknown mark [{item.mark}], use [x], [-] or [ ]']


def checklist_problems(items, folder, repo, final):
    if not items:
        yield 1, 'no step found, write each one as "- [ ] 1. <step>"'
    expected = 1
    for item in items:
        if item.number is None:
            yield item.line, f'the step has no number, expected {expected}'
        elif item.number != expected:
            yield item.line, f'step {item.number} stands where step {expected} belongs'
        expected = (item.number or expected) + 1
        for problem in item_problems(item, folder, repo, final):
            yield item.line, problem


def read_steps(text):
    steps = {}
    number = None
    for content in text.split('\n'):
        found = STEP.match(content)
        if found:
            number = int(found[1])
            steps[number] = found[2]
        elif content[:1].strip():
            number = None
        elif number is not None:
            steps[number] += '\n' + content
    return steps


def playbook_problems(items, steps):
    by_number = {item.number: item for item in reversed(items)}
    for number, step in steps.items():
        opening = SENTENCE.match(step)[0].rstrip('.?!:')
        item = by_number.get(number)
        if item is None:
            yield items[-1].line if items else 1, f'playbook step {number} is missing: {opening}'
            continue
        if not one_line(item.text).startswith(one_line(opening)):
            yield item.line, f'step {number} must open as in the playbook: {opening}'
        if item.mark == '-' and 'no skip' in step.lower():
            yield item.line, f'the playbook allows no skip of step {number}'


def check_checklist(folder, repo, final, steps):
    path = folder / 'checklist.md'
    if not path.is_file():
        return [], [(path, 1, 'the file is missing')]
    items = read_items(read(path))
    found = [*checklist_problems(items, folder, repo, final), *playbook_problems(items, steps)]
    return items, [(path, *problem) for problem in sorted(found, key=lambda problem: problem[0])]


def read_header(text):
    header = {}
    for line, content in enumerate(text.split('\n')[:len(HEADER)], 1):
        key, colon, value = content.partition(':')
        if colon and key in HEADER and key not in header:
            header[key] = (line, value.strip())
    return header


def header_problems(header):
    for key in HEADER:
        if key not in header:
            yield 1, f'no "{key}:" line in the first {len(HEADER)} lines'
        elif not header[key][1]:
            yield header[key][0], f'"{key}:" is empty'
    if list(header) != [key for key in HEADER if key in header]:
        yield 1, f'the header lines must be in this order: {", ".join(HEADER)}'
    line, word = header.get('Verdict', (1, ''))
    if word and word not in [*PASSING, 'FAIL']:
        yield line, f'unknown verdict {word}, use PASS, PASS+NOTES or FAIL'
    line, sha = header.get('Commit', (1, ''))
    if sha and not FULL_SHA.fullmatch(sha):
        yield line, f'"Commit:" needs one full SHA, not {sha}'


def check_verdicts(folder):
    paths = sorted(folder.glob('verdict-*.md'), key=lambda path: (len(path.name), path.name))
    passed = []
    problems = []
    for path in paths:
        header = read_header(read(path))
        found = list(header_problems(header))
        problems += [(path, *problem) for problem in found]
        if not found and header['Verdict'][1] in PASSING:
            passed.append(header['Commit'][1])
    return paths, passed, problems


def patch_id(repo, trunk, commit):
    base = ask_git(repo, 'merge-base', trunk, commit)
    if base is None:
        return None
    patch = git(repo, 'diff-tree', '-p', '--binary', '--full-index', '--no-ext-diff', base, commit)
    # Without --verbatim, a change of indentation alone keeps the same id.
    return git(repo, 'patch-id', '--verbatim', data=patch).split()[:1]


def has_same_patch(repo, trunk, head, commits):
    patch = patch_id(repo, trunk, head)
    return bool(patch) and any(patch_id(repo, trunk, commit) == patch for commit in commits)


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('folder', type=Path, help='the folder that holds checklist.md')
    parser.add_argument('--repo', help='checkout that holds the commits')
    parser.add_argument('--head', help='refuse unless a passing verdict covers this commit, by SHA or by git patch-id')
    parser.add_argument('--trunk', help=(
        'patches start at the merge base with this ref (default: the first of ' + ', '.join(TRUNKS) + '). '
        'After the parent of a stacked change lands, name the trunk commit before that merge'))
    parser.add_argument('--final', action='store_true', help='refuse open steps')
    parser.add_argument('--playbook', type=Path, help='refuse steps that differ from the numbered steps of this file')
    return parser, parser.parse_args()


def main():
    sys.stdout.reconfigure(errors='backslashreplace')
    parser, args = parse_args()
    if not args.folder.is_dir():
        parser.error(f'no such folder: {args.folder}')
    if args.head and not args.repo:
        parser.error('--head needs --repo')
    try:
        if args.repo and ask_git(args.repo, 'rev-parse', '--git-dir') is None:
            parser.error(f'not a git repository: {args.repo}')
        head = find_commit(args.repo, args.head) if args.head else None
        if args.head and head is None:
            parser.error(f'the repository holds no commit {args.head}')
        steps = read_steps(read(args.playbook)) if args.playbook else {}
        if args.playbook and not steps:
            parser.error(f'no numbered steps in {args.playbook}')

        items, problems = check_checklist(args.folder, args.repo, args.final, steps)
        verdicts, passed, found = check_verdicts(args.folder)
        problems += found
        if head and head not in passed:
            trunk = args.trunk or next((name for name in TRUNKS if find_commit(args.repo, name)), None)
            if trunk is None or not find_commit(args.repo, trunk):
                parser.error('no trunk found, name it with --trunk')
            if not has_same_patch(args.repo, trunk, head, passed):
                last = verdicts[-1] if verdicts else args.folder / 'verdict-1.md'
                problems.append((last, 1, f'no PASS or PASS+NOTES verdict covers {head}, for a stacked change see --trunk in --help'))
    except (OSError, subprocess.CalledProcessError) as error:
        parser.error(str(error))

    for path, line, problem in problems:
        print(f'{path}:{line}: {problem}')
    if problems:
        return 1
    done, skipped, still_open = ([item.mark for item in items].count(mark) for mark in 'x- ')
    covered = f'; {head} covered' if head else ''
    print(f'OK: steps {done} done, {skipped} skipped, {still_open} open; verdicts {len(verdicts)}{covered}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
