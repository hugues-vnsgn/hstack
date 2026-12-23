"""Check the checklist.md and verdict-<n>.md files of one run. It only reads them."""

import argparse
from collections import namedtuple
import os
from pathlib import Path
import re
import subprocess
import sys


HEADER = ['Verdict', 'Commit', 'Builder', 'Reviewer', 'hStack']
WORDS = ['PASS', 'PASS+NOTES', 'FAIL']
TRUNKS = ['origin/HEAD', 'origin/main', 'origin/master', 'main', 'master']
ITEM = re.compile(r'[-*+] \[([^\]]*)\](?:\s+|$)(?:([0-9]{1,6})\.(?:\s+|$))?(.*)')
ENDING = re.compile(r'(?<!\S)(evidence|skip):', re.IGNORECASE)
# An ending stops at a blank line or a code block. Closing words may follow.
AFTER = re.compile(r'\n\s*(?:\n|```|~~~)')
PLACEHOLDER = re.compile(r'<[^<>]*>')
CODE = re.compile(r'^(([`~])\2{2,})(?!\2)[^`\n]*$.*?^ {0,3}\1\2*[ \t]*$', re.MULTILINE | re.DOTALL)
# Each copied list item may get its own box, as in "four todo items".
INNER_BOX = re.compile(r'^([ \t]+[-*+]) \[[ x-]\](?= )', re.MULTILINE)
HEADING = re.compile(r'\n#{1,6} ')
STEP = re.compile(r'([0-9]{1,6})\. (.*)')
SENTENCE = re.compile(r'.*?[.?!](?=[*_`)"\']*(?:\s|$))|.*')
COMMIT = re.compile(r'[0-9a-f]{7,64}')
FULL_SHA = re.compile(r'[0-9a-f]{40}|[0-9a-f]{64}')
VERDICT_FILE = re.compile(r'verdict-([1-9][0-9]*)\.md')

Item = namedtuple('Item', 'line mark number text')
Verdict = namedtuple('Verdict', 'path word commit')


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


def lines_of(text):
    """The lines, with each code block at the left margin indented, because only a line at the margin opens a step."""
    return INNER_BOX.sub(r'\1', CODE.sub(lambda code: ' ' + code[0].replace('\n', '\n '), text)).split('\n')


def read_items(text):
    items = []
    for line, content in enumerate(lines_of(text), 1):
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
        record = [folder / 'checklist.md', folder, *folder.resolve().parents]
        if any(os.path.samefile(path, own) for own in record):
            return f'the checklist or a folder that holds it is not evidence: {pointer}'
        held = os.listdir(path) if os.path.isdir(path) else os.path.getsize(path)
        return None if held else f'evidence is empty: {pointer}'
    if not COMMIT.fullmatch(pointer):
        return f'evidence is neither an existing path nor a commit: {pointer}'
    if repo is None:
        return f'pass --repo to check commit {pointer}'
    return None if find_commit(repo, pointer) else f'the repository holds no commit {pointer}'


def own_words(text, step):
    """What follows the part of the text that copies the playbook's step."""
    end = 0
    for word, copied in zip(re.finditer(r'\S+', text), step.split()):
        if word[0] != copied:
            break
        # The next word tells whether this is the playbook's "skip:" or the item's own.
        if not ENDING.fullmatch(word[0]):
            end = word.end()
    return text[end:]


def item_problems(item, folder, repo, final, step):
    text = own_words(HEADING.split(item.text)[0], step)
    kind, value = '', ''
    for ending in ENDING.finditer(text):
        kind, value = ending[1].lower(), one_line(AFTER.split(text[ending.end():])[0])
    if item.mark == 'x':
        if kind == 'skip':
            return ['a done step has a skip reason, mark it [-] if it did not run']
        pointers = [pointer.strip() for pointer in value.split(',') if pointer.strip()]
        if not pointers:
            return ['done without evidence, end the step with "evidence: <path or commit>"']
        return list(filter(None, (pointer_problem(pointer, folder, repo) for pointer in pointers)))
    if item.mark == '-':
        if kind == 'skip' and re.search(r'\w', PLACEHOLDER.sub('', value)):
            return []
        return ['skipped without a reason, end the step with "skip: <reason>"']
    if item.mark == ' ':
        return ['the step is still open'] if final else []
    return [f'unknown mark [{item.mark}], use [x], [-] or [ ]']


def checklist_problems(items, folder, repo, final, steps):
    if not items:
        yield 1, 'no step found, write each one as "- [ ] 1. <step>"'
    expected = 1
    for item in items:
        if item.number is None:
            yield item.line, f'the step has no number, expected {expected}'
        elif item.number != expected:
            yield item.line, f'step {item.number} stands where step {expected} belongs'
        expected = (item.number or expected) + 1
        for problem in item_problems(item, folder, repo, final, steps.get(item.number, '')):
            yield item.line, problem


def read_steps(text):
    steps = {}
    number = None
    # In Markdown, a code block at the left margin ends the step above it.
    for content in INNER_BOX.sub(r'\1', CODE.sub('```', text)).split('\n'):
        found = STEP.match(content)
        if found:
            number = int(found[1])
            steps[number] = found[2]
        elif content[:1].strip():
            number = None
        elif number is not None:
            steps[number] += '\n' + content
    return steps


def copy_problem(text, step):
    """Where the text first differs from the playbook's step. Own words may follow the whole step."""
    copy, whole = text.split(), step.split()
    same = next((at for at, word in enumerate(whole) if copy[at:at + 1] != [word]), None)
    if same is None:
        return None
    after = f'after "{" ".join(whole[max(same - 4, 0):same])}"' if same else 'at its start'
    wanted, found = (' '.join(words[same:same + 8]) for words in (whole, copy))
    found = f'"{found}"' if found else 'nothing more'
    return (f'differs from the playbook {after}: the playbook has "{wanted}", the checklist has {found}. '
            'Copy the whole step again. Your own words and "evidence:" or "skip:" come after it')


def playbook_problems(items, steps):
    by_number = {item.number: item for item in reversed(items)}
    for number, step in steps.items():
        item = by_number.get(number)
        if item is None:
            opening = SENTENCE.match(step)[0].rstrip('.?!:')
            yield items[-1].line if items else 1, f'playbook step {number} is missing: {opening}'
            continue
        problem = copy_problem(item.text, step)
        if problem:
            yield item.line, f'step {number} {problem}'
        if item.mark == '-' and 'no skip' in step.lower():
            yield item.line, f'the playbook allows no skip of step {number}'


def check_checklist(folder, repo, final, steps):
    path = folder / 'checklist.md'
    if not path.is_file():
        return [], [(path, 1, 'the file is missing')]
    items = read_items(read(path))
    found = [*checklist_problems(items, folder, repo, final, steps), *playbook_problems(items, steps)]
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
    if word and word not in WORDS:
        yield line, f'unknown verdict {word}, use PASS, PASS+NOTES or FAIL'
    line, sha = header.get('Commit', (1, ''))
    if sha and not FULL_SHA.fullmatch(sha):
        yield line, f'"Commit:" needs one full SHA, not {sha}'


def verdict_number(path):
    found = VERDICT_FILE.fullmatch(path.name)
    return int(found[1]) if found else 0


def check_verdicts(folder):
    paths = sorted(folder.glob('verdict-*.md'), key=lambda path: (verdict_number(path), path.name))
    verdicts = []
    problems = []
    for path in paths:
        header = read_header(read(path))
        found = list(header_problems(header))
        if not verdict_number(path):
            found.append((1, 'name the file verdict-<n>.md, with n from 1, because the highest number decides'))
        problems += [(path, *problem) for problem in found]
        if not found:
            verdicts.append(Verdict(path, header['Verdict'][1], header['Commit'][1]))
    return paths, verdicts, problems


def patch_id(repo, trunk, commit):
    base = ask_git(repo, 'merge-base', trunk, commit)
    if base is None:
        return None
    patch = git(repo, 'diff-tree', '-p', '--binary', '--full-index', '--no-ext-diff', base, commit)
    # Without --verbatim, a change of indentation alone keeps the same id.
    return git(repo, 'patch-id', '--verbatim', data=patch).split()[:1]


def covering(repo, bases, head, verdicts):
    patch = patch_id(repo, bases[0], head)
    return [verdict for verdict in verdicts if verdict.commit == head
            or patch and any(patch_id(repo, base, verdict.commit) == patch for base in bases)]


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('folder', type=Path, help='the folder that holds checklist.md')
    parser.add_argument('--repo', help='checkout that holds the commits')
    parser.add_argument('--head', help='refuse unless the newest verdict that covers this commit, by SHA or by git patch-id, passes')
    parser.add_argument('--trunk', help=(
        'patches start at the merge base with this ref (default: the first of ' + ', '.join(TRUNKS) + ')'))
    parser.add_argument('--parent', help=(
        'after the parent of a stacked change lands, the parent commit that the newest verdict was stacked on: '
        'the patch of a verdict may also start at the merge base with it'))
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
        for name in filter(None, (args.head, args.trunk, args.parent)):
            if args.head and not find_commit(args.repo, name):
                parser.error(f'the repository holds no commit {name}')
        head = find_commit(args.repo, args.head) if args.head else None
        steps = read_steps(read(args.playbook)) if args.playbook else {}
        if args.playbook and not steps:
            parser.error(f'no numbered steps in {args.playbook}')

        items, problems = check_checklist(args.folder, args.repo, args.final, steps)
        paths, verdicts, found = check_verdicts(args.folder)
        problems += found
        if head:
            covers = verdicts[-1:]
            if not covers or covers[0].commit != head:
                trunk = args.trunk or next((name for name in TRUNKS if find_commit(args.repo, name)), None)
                if trunk is None:
                    parser.error('no trunk found, name it with --trunk')
                covers = covering(args.repo, [trunk, args.parent] if args.parent else [trunk], head, verdicts)
            if not covers:
                last = paths[-1] if paths else args.folder / 'verdict-1.md'
                problems.append((last, 1, f'no verdict covers {head}, for a stacked change whose parent landed see --parent in --help'))
            elif covers[-1].word == 'FAIL':
                problems.append((covers[-1].path, 1, f'the newest verdict that covers {head} is FAIL'))
    except (OSError, subprocess.CalledProcessError) as error:
        parser.error(str(error))

    for path, line, problem in problems:
        print(f'{path}:{line}: {problem}')
    if problems:
        return 1
    done, skipped, still_open = ([item.mark for item in items].count(mark) for mark in 'x- ')
    covered = f'; {head} covered' if head else ''
    print(f'OK: steps {done} done, {skipped} skipped, {still_open} open; verdicts {len(paths)}{covered}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
