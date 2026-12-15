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
    """Each (file, pattern, expected value) names one sentence that quotes a fact held elsewhere.
    The list is the coverage: a sentence that is not listed here is not checked."""
    pin = json.loads((root / 'docs/upstream/pin.json').read_text())
    version = json.loads((root / 'plugin/.claude-plugin/plugin.json').read_text())['version']
    skills = len(list((root / 'plugin/skills').glob('*/SKILL.md')))
    invocable = sum(1 for path in (root / 'plugin/skills').glob('*/SKILL.md')
                    if not re.search(r'^disable-model-invocation:\s*true\s*$', path.read_text().split('---', 2)[1], re.M))
    receipt = json.loads((root / 'docs/upstream/consolidation.json').read_text())
    upstream_skills = len(receipt['public_skills']) - len(receipt['external_skills']) - len(receipt['authored_skills'])
    files, pinned = str(pin['file_count']), pin['version']
    return [
        ('README.md', r'The pin is upstream (\S+) and', pinned),
        ('README.md', r'the skill count is (\d+)\.', str(skills)),
        ('README.md', r"of hStack's (\d+)\b", str(skills)),
        ('plugin/README.md', r'^- (\d+) skills\.', str(skills)),
        ('docs/TEST-COVERAGE.md', r'compare all (\d+) public names', str(skills)),
        ('docs/upstream/README.md', r'retain all (\d+) top-level skills', str(upstream_skills)),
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


def row_modules(rows, current):
    """Map each accounting row to the test modules it counts, from its own Evidence cell only."""
    assigned = {}
    for group, _, evidence in rows:
        counted = [module for module, _ in MODULE_COUNT.findall(evidence)]
        lead = re.match(r'(test_\w+)(?: and (test_\w+))?;', evidence)
        assigned[group] = counted or ROW_MODULES.get(group) or [m for m in (lead.groups() if lead else ()) if m]
    if REMAINDER_ROW in assigned:
        taken = {module for group, modules in assigned.items() if group != REMAINDER_ROW for module in modules}
        assigned[REMAINDER_ROW] = sorted({module for module, _ in MODULE_COUNT.findall(current)} - taken)
    return assigned


def accounting(root, per):
    """Return (errors, corrected coverage text, corrected core text). A table whose rows do not
    split the collected modules one to one is reported and left as it is."""
    coverage, core = (root / COVERAGE).read_text(), (root / CORE).read_text()
    current, marker, history = coverage.partition(HISTORY_STARTS)
    rows = [row for row in ROW.findall(current) if row[0] != 'Total collected']
    assigned = row_modules(rows, current)
    owners = collections.Counter(module for modules in assigned.values() for module in modules)
    errors = [f'{COVERAGE}: row "{group}" names no test module' for group, modules in assigned.items() if not modules]
    errors += [f'{COVERAGE}: {module} is counted in {count} rows' for module, count in sorted(owners.items()) if count > 1]
    errors += [f'{COVERAGE}: names {module}, which collects no tests' for module in sorted(set(owners) - set(per))]
    missing = sorted(set(per) - set(owners))
    if missing:
        errors.append(f'{COVERAGE}: no accounting row names {", ".join(missing)}; add one row per new test module')
    if errors:
        return errors, coverage, core
    total = sum(per.values())
    fixed = MODULE_COUNT.sub(lambda m: f'{m[1]} ({per[m[1]]})', current)
    for group, modules in assigned.items():
        actual = sum(per[module] for module in modules)
        fixed = re.sub(r'^(\| ' + re.escape(group) + r' \| )\d+( \|)', lambda m: f'{m[1]}{actual}{m[2]}', fixed, count=1, flags=re.M)
        if group == REMAINDER_ROW:
            fixed = re.sub(r'The \d+ historical modules are', f'The {actual} historical modules are', fixed)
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
    listing = subprocess.run(['git', 'ls-files', '-z'], cwd=root, capture_output=True, text=True)
    # Judge by what git tracks: an untracked local copy must not hide a path a clone will lack.
    tracked = set(listing.stdout.split('\0')) if listing.returncode == 0 and listing.stdout else None

    def present(target):
        if tracked is None:
            return (root / target).exists()
        target = target.rstrip('/')
        return target in tracked or any(name.startswith(target + '/') for name in tracked)

    errors = []
    for pattern in INSTRUCTIONS:
        for path in sorted(root.glob(pattern)):
            name = path.relative_to(root).as_posix()
            text = path.read_text()
            for target in REPO_PATH.findall(text):
                target = target.rstrip('.,;:)').split('#')[0].split(':')[0]
                ignored = subprocess.run(['git', 'check-ignore', '-q', target], cwd=root, capture_output=True)
                if not present(target) and ignored.returncode != 0:
                    errors.append(f'{name}: names `{target}`, which does not exist')
            if name.startswith('.claude/agents/'):
                front = text.split('---', 2)[1] if text.startswith('---') else ''
                block = re.search(r'^skills:\n((?:\s+- .+\n)+)', front, re.M)
                for skill in re.findall(r'- (\S+)', block[1] if block else ''):
                    if not present(f'.claude/skills/{skill}/SKILL.md'):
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
