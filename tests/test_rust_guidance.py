from pathlib import Path
import re
import unittest

from test_host_adapters import InstalledFixture


class InstalledRustGuidance(InstalledFixture, unittest.TestCase):
    def read(self, path):
        result = self.bound('read-workflow', path)
        self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout

    def skill(self):
        return (self.plugin / 'skills/rust-best-practices/SKILL.md').read_text()

    def test_host_contract_routes_rust_files_to_the_baseline(self):
        host = self.read('adapters/host.md')
        self.assertIn('| Reading or editing Rust files or `Cargo.toml` | [Rust scope](host-rust.md) |', host)
        scope = ' '.join(self.read('adapters/host-rust.md').split())
        self.assertIn('Before reading or editing a `.rs` file or a `Cargo.toml`, read '
                      '`../skills/rust-best-practices/SKILL.md` in full.', scope)
        self.assertIn('`paths` metadata establishes no auto-load.', scope)
        self.assertIn('a brief that reaches Rust source carries the skill\'s absolute path', scope)
        target = (self.plugin / 'adapters/../skills/rust-best-practices/SKILL.md').resolve()
        self.assertIn('name: rust-best-practices', target.read_text())

    def test_baseline_reads_the_crate_before_writing(self):
        text = ' '.join(self.skill().split())
        self.assertIn('read the crate\'s and the workspace\'s `Cargo.toml`: `edition`, `rust-version`, '
                      'workspace members, `[lints]`, and the crates already in `[dependencies]`.', text)

    def test_gates_are_ordered_commands_that_report_missing_tools(self):
        text = self.skill()
        gates = text.split('## Gates\n', 1)[1].split('\n## ', 1)[0]
        steps = re.findall(r'^\d+\. (.+)$', gates, re.M)
        self.assertEqual([re.search(r'`([^`]+)`', step).group(1) for step in steps], [
            'cargo fmt --all --check',
            'cargo clippy --all-targets --all-features -j 2 -- -D warnings',
            'cargo clippy -j 2 -- -D clippy::unwrap_used -D clippy::undocumented_unsafe_blocks',
            'cargo nextest run --build-jobs 2',
            'cargo deny check',
            'unsafe',
            'proptest',
        ])
        self.assertIn('`cargo +nightly miri test`', steps[5])
        self.assertIn('A tool that is not installed is a gate not run, never a pass.', gates)
        self.assertIn('run one cargo command at a time with `-j 2`', gates)

    def test_every_reference_is_linked_once_and_loads_on_a_condition(self):
        text = self.skill()
        linked = re.findall(r'^- [^\n]+: \[[^\]]+\]\((references/[^)]+)\)\.$', text, re.M)
        shipped = sorted('references/' + p.name
                         for p in (self.plugin / 'skills/rust-best-practices/references').iterdir())
        self.assertEqual(sorted(linked), shipped)
        self.assertEqual(len(set(linked)), len(linked))
        for reference in linked:
            self.assertTrue(self.read('skills/rust-best-practices/' + reference).startswith('# '))

    def test_baseline_stays_short(self):
        self.assertLessEqual(len(self.skill().splitlines()), 60)


if __name__ == '__main__':
    unittest.main()
