#!/usr/bin/env python3
"""Prose that restates the code must agree with it.

Checks the facts current docs quote (pin, file and skill counts, version), the test accounting
against unittest collection, and the paths that agent instructions name. `--fix` rewrites the
test counts in place, so nobody edits them by hand.
"""
import argparse
import collections
import json
from pathlib import Path
import re
import subprocess
import sys
import unittest

sys.dont_write_bytecode = True
ROOT = Path(__file__).resolve().parents[1]
COVERAGE = 'docs/TEST-COVERAGE.md'
CORE = 'docs/CORE-RESTORATION.md'
# The accounting section ends where the per-change history starts, when the file keeps one.
HISTORY_STARTS = '\nThe approved-proof candidate'
TOTALS = ((COVERAGE, r'(\| Total collected \| )(\d+)( \|)'), (COVERAGE, r'()(\d+)( Python cases)'),
          (COVERAGE, r'(\*\*)(\d+)( top-level unittest cases)'), (CORE, r'(current candidate collects )(\d+)( tests)'))
# Rows whose Evidence cell does not lead with the module that fills them.
ROW_MODULES = {'Current checker, historical 0.1.0 fixtures': ['test_check_plugin'],
               'Historical 0.2.0 restoration driver': ['test_core_restoration']}
REMAINDER_ROW = 'Historical 0.1.0 contracts'
ROW = re.compile(r'^\| ([^|]+?) \| (\d+) \| ([^|\n]*) \|$', re.M)
MODULE_COUNT = re.compile(r'\b(test_\w+) \((\d+)\)')
INSTRUCTIONS = ('AGENTS.md', 'docs/agents/*.md', '.claude/agents/*.md')
REPO_PATH = re.compile(r'`((?:scripts|docs|plugin|tests|provenance|\.claude|\.github)/[^`\s<>*${}]+)`')


def facts(root):
    """Each (file, pattern, expected value) names one sentence that quotes a fact held elsewhere."""
    pin = json.loads((root / 'docs/upstream/pin.json').read_text())
    version = json.loads((root / 'plugin/.claude-plugin/plugin.json').read_text())['version']
    skills = len(list((root / 'plugin/skills').glob('*/SKILL.md')))
    invocable = sum(1 for path in (root / 'plugin/skills').glob('*/SKILL.md')
                    if not re.search(r'^disable-model-invocation:\s*true\s*$', path.read_text().split('---', 2)[1], re.M))
    files, pinned = str(pin['file_count']), pin['version']
    return [
        ('README.md', r'The pin is upstream (\S+) and', pinned),
        ('README.md', r'the skill count is (\d+)\.', str(skills)),
        ('plugin/README.md', r'^- (\d+) skills\.', str(skills)),
        ('plugin/adapters/host-special-skills.md', r'All (\d+) top-level skills are registered', str(skills)),
        ('docs/upstream/README.md', r'^All (\d+) pstack \S+ source files', files),
        ('docs/upstream/README.md', r'^All \d+ pstack (\S+) source files', pinned),
        ('docs/upstream/README.md', r'The current pin is \[cursor/plugins pstack ([\d.]+)\]', pinned),
        ('docs/upstream/README.md', r'The current pin is \[[^\]]+\]\(https://github\.com/cursor/plugins/tree/([0-9a-f]+)/', pin['revision']),
        ('docs/upstream/README.md', r'the other (\d+) bundled skills are user-only', str(skills - invocable)),
        ('docs/CORE-RESTORATION.md', r'retains (\d+) files from upstream', files),
        ('docs/CORE-RESTORATION.md', r'retains \d+ files from upstream (\S+) at', pinned),
        ('docs/NATIVE-CONSOLIDATION.md', r'^All (\d+) original source files at the current pin', files),
        ('docs/NATIVE-CONSOLIDATION.md', r'at the current pin, upstream ([\d.]+),', pinned),
        ('docs/NATIVE-CONSOLIDATION.md', r'The other (\d+) bundled skills', str(skills - invocable)),
        ('docs/MAINTAINER-GUIDE.md', r'verify all (\d+) archived upstream files', files),
        ('docs/MAINTAINER-GUIDE.md', r'carries version (\d+\.\d+\.\d+)', version),
        ('docs/DEVELOPER-GUIDE.md', r'^# Use hStack (\d+\.\d+\.\d+)', version),
        ('docs/DEVELOPER-GUIDE.md', r'This guide is for version (\d+\.\d+\.\d+)', version),
    ]


def fact_errors(root):
    errors = []
    for name, pattern, expected in facts(root):
        path = root / name
        if not path.is_file():
            continue
        found = re.findall(pattern, path.read_text(), re.M)
        if not found:
            errors.append(f'{name}: no sentence matches /{pattern}/; update the pattern in check_docs.py with the sentence')
        errors += [f'{name}: says {value}, the source says {expected} (/{pattern}/)' for value in found if value != expected]
    return errors


def collected(root):
    per = collections.Counter()

    def walk(suite):
        for item in suite:
            if isinstance(item, unittest.TestSuite):
                walk(item)
            else:
                per[type(item).__module__] += 1
    # A fresh loader: the default one keeps the caller's -k filter and would undercount.
    walk(unittest.TestLoader().discover(str(root / 'tests'), top_level_dir=str(root / 'tests')))
    return per


def accounting(root, per):
    """Return (errors, corrected coverage text, corrected core text)."""
    coverage, core = (root / COVERAGE).read_text(), (root / CORE).read_text()
    current, marker, history = coverage.partition(HISTORY_STARTS)
    total, errors = sum(per.values()), []
    fixed = MODULE_COUNT.sub(lambda m: f'{m[1]} ({per[m[1]]})' if m[1] in per else m[0], current)
    rows = [row for row in ROW.findall(fixed) if row[0] != 'Total collected']
    named = set(MODULE_COUNT.findall(fixed) and [m for m, _ in MODULE_COUNT.findall(fixed)])
    elsewhere = ''.join(evidence for group, _, evidence in rows if group != REMAINDER_ROW)
    for group, count, evidence in rows:
        lead = re.match(r'(test_\w+)(?: and (test_\w+))?;', evidence)
        modules = ROW_MODULES.get(group) or [m for m in (lead.groups() if lead else ()) if m]
        modules = [m for m in sorted(named) if m in evidence] or modules
        if group == REMAINDER_ROW:
            modules = [m for m in sorted(named) if m not in elsewhere]
        named.update(modules)
        if not modules:
            errors.append(f'{COVERAGE}: row "{group}" names no test module')
            continue
        actual = sum(per[m] for m in modules)
        fixed = fixed.replace(f'| {group} | {count} |', f'| {group} | {actual} |')
        fixed = re.sub(r'The \d+ historical modules are', f'The {actual} historical modules are', fixed) \
            if group == REMAINDER_ROW else fixed
    missing = sorted(set(per) - named)
    if missing:
        errors.append(f'{COVERAGE}: no accounting row names {", ".join(missing)}; add one row per new test module')
    texts = {COVERAGE: fixed + marker + history, CORE: core}
    for name, pattern in TOTALS:
        texts[name], hits = re.subn(pattern, lambda m: f'{m[1]}{total}{m[3]}', texts[name], count=1)
        if not hits:
            errors.append(f'{name}: no total matches /{pattern}/')
    if texts[COVERAGE] != coverage or texts[CORE] != core:
        errors.append(f'{COVERAGE} or {CORE}: test counts differ from the {total} collected cases; '
                      'run `python3 scripts/check_docs.py --fix`')
    return errors, texts[COVERAGE], texts[CORE]


def reference_errors(root):
    errors = []
    for pattern in INSTRUCTIONS:
        for path in sorted(root.glob(pattern)):
            name = path.relative_to(root).as_posix()
            text = path.read_text()
            for target in REPO_PATH.findall(text):
                target = target.rstrip('.,;:)').split('#')[0].split(':')[0]
                ignored = subprocess.run(['git', 'check-ignore', '-q', target], cwd=root, capture_output=True)
                if not (root / target).exists() and ignored.returncode != 0:
                    errors.append(f'{name}: names `{target}`, which does not exist')
            if name.startswith('.claude/agents/'):
                front = text.split('---', 2)[1] if text.startswith('---') else ''
                block = re.search(r'^skills:\n((?:\s+- .+\n)+)', front, re.M)
                for skill in re.findall(r'- (\S+)', block[1] if block else ''):
                    if not (root / '.claude/skills' / skill / 'SKILL.md').is_file():
                        errors.append(f'{name}: preloads the skill `{skill}`, which this repository does not track')
    return errors


def adr_errors(root):
    seen, errors = set(), []
    for path in sorted((root / 'docs/adr').glob('*.md')):
        match = re.fullmatch(r'(\d{4})-[a-z0-9]+(?:-[a-z0-9]+)*\.md', path.name)
        if not match:
            errors.append(f'docs/adr/{path.name}: name an ADR NNNN-kebab-slug.md')
        elif match[1] in seen:
            errors.append(f'docs/adr/{path.name}: ADR number {match[1]} is already taken')
        else:
            seen.add(match[1])
    return errors


def main(argv=None, root=ROOT):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--fix', action='store_true', help='rewrite the test counts, then check')
    args = parser.parse_args(argv)
    per = collected(root)
    errors, coverage, core = accounting(root, per)
    if args.fix:
        (root / COVERAGE).write_text(coverage)
        (root / CORE).write_text(core)
        errors, _, _ = accounting(root, per)
    errors += fact_errors(root) + reference_errors(root) + adr_errors(root)
    if errors:
        print('\n'.join(errors), file=sys.stderr)
        return 1
    print(f'PASS: quoted facts, {sum(per.values())} accounted tests, instruction paths and ADR numbers')
    return 0


if __name__ == '__main__':
    sys.exit(main())
