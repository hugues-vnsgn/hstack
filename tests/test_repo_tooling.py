"""The scripts that stand in for written repository rules: worktrees, quoted facts and test counts."""
import collections
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
import check_docs


def git(cwd, *args):
    return subprocess.run(['git', '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', *args], cwd=cwd,
                          text=True, capture_output=True)


class WorktreeScript(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix='hstack-worktree-')
        self.addCleanup(temp.cleanup)
        base = Path(temp.name).resolve()
        self.origin, self.repo = base / 'origin.git', base / 'repo'
        git(base, 'init', '-q', '--bare', '-b', 'main', str(self.origin))
        git(base, 'clone', '-q', str(self.origin), str(self.repo))
        (self.repo / 'file').write_text('one\n')
        git(self.repo, 'add', 'file')
        git(self.repo, 'commit', '-q', '-m', 'one')
        git(self.repo, 'push', '-q', '-u', 'origin', 'HEAD:main')

    def run_script(self, *args, cwd=None):
        return subprocess.run(['sh', str(ROOT / 'scripts/worktree.sh'), *args], cwd=cwd or self.repo, text=True,
                              capture_output=True)

    def test_a_new_branch_lands_beside_the_repository_on_origin_main_with_no_upstream(self):
        (self.repo / 'file').write_text('local only\n')
        git(self.repo, 'commit', '-q', '-am', 'unpushed')
        result = self.run_script('feat/first-task')
        self.assertEqual(result.returncode, 0, result.stderr)
        path = Path(result.stdout.strip())
        self.assertEqual(path, Path(str(self.repo) + '.worktrees') / 'feat/first-task')
        self.assertEqual(git(path, 'branch', '--show-current').stdout.strip(), 'feat/first-task')
        self.assertEqual((path / 'file').read_text(), 'one\n')
        self.assertNotEqual(git(path, 'rev-parse', '--abbrev-ref', 'feat/first-task@{upstream}').returncode, 0)

    def test_a_held_branch_prints_its_worktree_from_any_checkout(self):
        first = self.run_script('fix/held').stdout.strip()
        again = self.run_script('fix/held', cwd=first)
        self.assertEqual((again.returncode, again.stdout.strip()), (0, first))

    def test_an_existing_branch_without_a_worktree_is_attached(self):
        git(self.repo, 'branch', 'feat/waiting')
        result = self.run_script('feat/waiting')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(git(result.stdout.strip(), 'branch', '--show-current').stdout.strip(), 'feat/waiting')

    def test_a_parallel_writer_branches_from_the_named_base(self):
        owner = Path(self.run_script('feat/owner').stdout.strip())
        (owner / 'file').write_text('two\n')
        git(owner, 'commit', '-q', '-am', 'two')
        result = self.run_script('feat/owner-1', 'feat/owner', cwd=owner)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((Path(result.stdout.strip()) / 'file').read_text(), 'two\n')

    def test_other_branch_names_are_refused_before_anything_is_created(self):
        for name in ('main', 'agent/1-x', 'feat/Upper', 'feat/', 'docs/x', 'feat/a_b', 'feat/a/b'):
            with self.subTest(name=name):
                result = self.run_script(name)
                self.assertEqual(result.returncode, 2)
                self.assertIn('feat/<slug>', result.stderr)
        self.assertFalse(Path(str(self.repo) + '.worktrees').exists())


class NestedWorktree(unittest.TestCase):
    def test_a_worktree_inside_the_repository_is_named_as_the_failure(self):
        from release_snapshot import release_root
        with tempfile.TemporaryDirectory(prefix='hstack-nested-') as temp:
            repo = Path(temp) / 'package'
            shutil.copytree(release_root(), repo, ignore=shutil.ignore_patterns('.git', '__pycache__', 'planning'))
            nested = repo / '.worktrees/feat/inside'
            nested.mkdir(parents=True)
            (nested / '.git').write_text('gitdir: /elsewhere/.git/worktrees/inside\n')
            result = subprocess.run([sys.executable, str(ROOT / 'scripts/check_plugin.py'), str(repo),
                                     '--historical-release-0.1.0'], text=True, capture_output=True)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn('.worktrees/feat/inside: a git worktree inside the repository', result.stderr)
        self.assertIn('scripts/worktree.sh', result.stderr)


class DocsCheck(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix='hstack-docs-')
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def test_this_repository_passes(self):
        self.assertEqual(check_docs.main([]), 0)

    def test_a_quoted_fact_that_drifts_from_its_source_is_rejected(self):
        self.write('docs/upstream/pin.json', json.dumps({'version': '0.15.51', 'file_count': 643, 'revision': 'abc'}))
        self.write('plugin/.claude-plugin/plugin.json', json.dumps({'version': '1.2.3'}))
        self.write('plugin/skills/one/SKILL.md', '---\nname: one\n---\n')
        self.write('plugin/skills/two/SKILL.md', '---\nname: two\ndisable-model-invocation: true\n---\n')
        self.write('README.md', 'The pin is upstream 0.15.51 and the skill count is 2.\n')
        self.write('docs/DEVELOPER-GUIDE.md', '# Use hStack 1.2.3\n\nThis guide is for version 1.2.3.\n')
        self.assertEqual(check_docs.fact_errors(self.root), [])
        self.write('README.md', 'The pin is upstream 0.15.48 and the skill count is 3.\n')
        self.write('docs/DEVELOPER-GUIDE.md', '# Use hStack 1.2.3\n')
        errors = check_docs.fact_errors(self.root)
        self.assertEqual(len(errors), 3, errors)
        self.assertIn('README.md: says 0.15.48, the source says 0.15.51', errors[0])
        self.assertIn('README.md: says 3, the source says 2', errors[1])
        self.assertIn('docs/DEVELOPER-GUIDE.md: no sentence matches', errors[2])

    def test_fix_rewrites_every_test_count_from_collection(self):
        table = ('**3 top-level unittest cases**\n\n| Group | Collected cases | Evidence |\n|---|---:|---|\n'
                 '| Historical 0.1.0 contracts | 1 | Archive |\n| Current pairs | 2 | test_b (1), test_c (1) |\n'
                 '| Current single | 0 | test_d; one module |\n| Total collected | 3 | All |\n\n'
                 '3 Python cases.\n\nThe 1 historical modules are test_a (1).\n'
                 '\nThe approved-proof candidate had 9 cases, test_b (7).\n')
        self.write(check_docs.COVERAGE, table)
        self.write(check_docs.CORE, 'The current candidate collects 3 tests.\n')
        per = collections.Counter(test_a=4, test_b=2, test_c=1, test_d=5)
        errors, coverage, core = check_docs.accounting(self.root, per)
        self.assertEqual(len(errors), 1, errors)
        self.assertIn('run `python3 scripts/check_docs.py --fix`', errors[0])
        for line in ('**12 top-level unittest cases**', '| Historical 0.1.0 contracts | 4 | Archive |',
                     '| Current pairs | 3 | test_b (2), test_c (1) |', '| Current single | 5 | test_d; one module |',
                     '| Total collected | 12 | All |', '12 Python cases.', 'The 4 historical modules are test_a (4).',
                     'The approved-proof candidate had 9 cases, test_b (7).'):
            self.assertIn(line, coverage)
        self.assertEqual(core, 'The current candidate collects 12 tests.\n')
        self.write(check_docs.COVERAGE, coverage)
        self.write(check_docs.CORE, core)
        self.assertEqual(check_docs.accounting(self.root, per)[0], [])
        per['test_new'] = 2
        self.assertIn('no accounting row names test_new', check_docs.accounting(self.root, per)[0][0])

    def test_an_instruction_that_names_a_missing_path_or_skill_is_rejected(self):
        self.write('scripts/real.sh', '')
        self.write('.claude/skills/kept/SKILL.md', '')
        self.write('AGENTS.md', 'Run `scripts/real.sh`, then `scripts/gone.sh`. `scripts/<name>.sh` is a pattern.\n')
        self.write('.claude/agents/builder.md', '---\nname: builder\nskills:\n  - kept\n  - lost\n---\nBody.\n')
        self.assertEqual(check_docs.reference_errors(self.root), [
            'AGENTS.md: names `scripts/gone.sh`, which does not exist',
            '.claude/agents/builder.md: preloads the skill `lost`, which this repository does not track'])

    def test_adr_files_are_numbered_once_each(self):
        for name in ('0001-first.md', '0004-after-a-withdrawn-one.md'):
            self.write('docs/adr/' + name, '')
        self.assertEqual(check_docs.adr_errors(self.root), [])
        self.write('docs/adr/0004-second-claim.md', '')
        self.write('docs/adr/Notes.md', '')
        errors = check_docs.adr_errors(self.root)
        self.assertEqual(len(errors), 2, errors)
        self.assertIn('0004-second-claim.md: ADR number 0004 is already taken', errors[0])
        self.assertIn('Notes.md', errors[1])


if __name__ == '__main__':
    unittest.main()
