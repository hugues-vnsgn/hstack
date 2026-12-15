#!/usr/bin/env python3
"""Prose that restates the code must agree with it.

Checks the facts the docs quote (pin, file and skill counts) and the paths that agent
instructions name.
"""
import json
from pathlib import Path
import re
import subprocess
import sys

sys.dont_write_bytecode = True
ROOT = Path(__file__).resolve().parents[1]
INSTRUCTIONS = ('AGENTS.md', '.claude/agents/*.md')
CODE_SPAN = re.compile(r'`([^`\n]+)`')
# A repository path anywhere inside a code span, so `./scripts/x.sh` and `cd "$(scripts/x.sh ...)"` count.
REPO_PATH = re.compile(r'(?<![\w/.-])(?:\./)?((?:scripts|docs|plugin|provenance|\.claude|\.github)/[\w./-]*)(.?)')
MOBILE_PLAYBOOKS = {'build-doctor', 'mobile-proof', 'kmp-bridge-change', 'cmp-two-target-change'}


def facts(root):
    """Each (file, pattern, expected value) names one sentence that quotes a fact held elsewhere.
    The list is the coverage: a sentence that is not listed here is not checked."""
    pin = json.loads((root / 'docs/upstream/pin.json').read_text())
    receipt = json.loads((root / 'docs/upstream/consolidation.json').read_text())
    skills = len(list((root / 'plugin/skills').glob('*/SKILL.md')))
    invocable = sum(1 for path in (root / 'plugin/skills').glob('*/SKILL.md')
                    if not re.search(r'^disable-model-invocation:\s*true\s*$', path.read_text().split('---', 2)[1], re.M))
    upstream_skills = len(receipt['public_skills']) - len(receipt['external_skills']) - len(receipt['authored_skills'])
    files, pinned = str(pin['file_count']), pin['version']
    playbooks = {path.stem for path in (root / 'plugin/skills/hugues-mode/playbooks').glob('*.md')}
    generic = str(len(playbooks - MOBILE_PLAYBOOKS))
    principles = str(len(list((root / 'plugin/skills').glob('principle-*/SKILL.md'))))
    upstream_user_only = str(skills - invocable - len(receipt['external_skills']) - len(receipt['authored_skills']))
    return [
        ('README.md', r'The pin is upstream (\S+) and', pinned),
        ('README.md', r'the skill count is (\d+)\.', str(skills)),
        ('README.md', r"of hStack's (\d+)\s+skill names", str(skills)),
        ('README.md', r'The tree has (\d+) generic playbooks', generic),
        ('plugin/README.md', r'^- (\d+) skills\.', str(skills)),
        ('plugin/adapters/host-special-skills.md', r'All (\d+) top-level skills are registered', str(skills)),
        ('docs/upstream/README.md', r'retain all (\d+) top-level skills', str(upstream_skills)),
        ('docs/upstream/README.md', r'^All (\d+) pstack \S+ source files', files),
        ('docs/upstream/README.md', r'^All \d+ pstack (\S+) source files', pinned),
        ('docs/upstream/README.md', r'The current pin is \[cursor/plugins pstack ([\d.]+)\]', pinned),
        ('docs/upstream/README.md', r'The current pin is \[[^\]]+\]\(https://github\.com/cursor/plugins/tree/([0-9a-f]+)/', pin['revision']),
        ('docs/upstream/README.md', r'the other (\d+) bundled skills are user-only', str(skills - invocable)),
        ('docs/upstream/README.md', r'user-only \((\d+) from pstack,', upstream_user_only),
        ('docs/upstream/README.md', r'both upstream agents, (\d+) generic playbooks', generic),
        ('docs/upstream/README.md', r'^(\d+)-file inventory', files),
        ('docs/hstack-user-guide.html', r'There are (\d+) generic playbooks', generic),
        ('docs/guide/08-principles.md', r'hStack ships (\d+) principles', principles),
    ]


def fact_errors(root):
    errors = []
    for name, pattern, expected in facts(root):
        found = re.findall(pattern, (root / name).read_text(), re.M)
        if not found:
            errors.append(f'{name}: no sentence matches /{pattern}/; update the pattern in check_docs.py with the sentence')
        errors += [f'{name}: says {value}, the source says {expected} (/{pattern}/)' for value in found if value != expected]
    return errors


def reference_errors(root):
    listing = subprocess.run(['git', 'ls-files', '-z'], cwd=root, capture_output=True, text=True)
    # Judge by what git tracks: an untracked local copy must not hide a path a clone will lack.
    tracked = set(listing.stdout.split('\0')) if listing.returncode == 0 and listing.stdout else None

    def present(target):
        if tracked is None:
            return (root / target).exists()
        target = target.rstrip('/')
        return target in tracked or any(name.startswith(target + '/') for name in tracked)

    plain_ignores = [line.strip().strip('/') for line in (root / '.gitignore').read_text().splitlines()
                     if line.strip() and line[0] not in '#!' and '*' not in line] if (root / '.gitignore').is_file() else []

    def ignored(target):
        # Outside a repository git cannot say, so fall back to the plain folder lines of .gitignore.
        if tracked is None:
            return any(target.rstrip('/') == line or target.startswith(line + '/') for line in plain_ignores)
        return subprocess.run(['git', 'check-ignore', '-q', target], cwd=root, capture_output=True).returncode == 0

    errors = []
    for pattern in INSTRUCTIONS:
        for path in sorted(root.glob(pattern)):
            name = path.relative_to(root).as_posix()
            if tracked is not None and name not in tracked:
                continue
            text = path.read_text()
            named = {target.rstrip('.,;:)') for span in CODE_SPAN.findall(text)
                     for target, following in REPO_PATH.findall(span) if following not in tuple('<*${')}
            for target in sorted(named):
                if not present(target) and not ignored(target):
                    errors.append(f'{name}: names `{target}`, which does not exist')
            if name.startswith('.claude/agents/'):
                front = text.split('---', 2)[1] if text.startswith('---') else ''
                block = re.search(r'^skills:\n((?:\s+- .+\n)+)', front, re.M)
                for skill in re.findall(r'- (\S+)', block[1] if block else ''):
                    if not present(f'.claude/skills/{skill}/SKILL.md'):
                        errors.append(f'{name}: preloads the skill `{skill}`, which this repository does not track')
    return errors


def main(root=ROOT):
    errors = fact_errors(root) + reference_errors(root)
    if errors:
        print('\n'.join(errors), file=sys.stderr)
        return 1
    print('PASS: quoted facts and instruction paths')
    return 0


if __name__ == '__main__':
    sys.exit(main())
