import hashlib
import json
from pathlib import Path
import re
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
import check_core

PLUGIN = ROOT / 'plugin'
ADAPTER = PLUGIN / 'adapters/ui.md'
REFERENCES = PLUGIN / 'skills/hugues-mode/references'
VARIANTS = REFERENCES / 'ui-variants.md'
TASTE = REFERENCES / 'ui-taste.md'
SKILLS = PLUGIN / 'skills'
PROTOTYPE = PLUGIN / 'skills/hugues-mode/playbooks/prototype.md'
NOTICE = PLUGIN / 'adapters/ui-LICENSE'
ADR = next((ROOT / 'docs/adr').glob('0008-*.md'))


def adapter_rows():
    """Map each file the adapter's reference table names to the need its row states."""
    table = check_core.section(ADAPTER.read_text(), 'Which reference')
    rows = {}
    for line in table.splitlines():
        if line.startswith('| ') and not line.startswith(('| Need', '| ---')):
            need, read = line.split('|')[1:3]
            for target in re.findall(r'\]\(([^)#]+)(?:#[^)]*)?\)', read):
                rows[target] = need.strip()
    return rows


def recorded(reference):
    """Where one adapted reference must be named: the notice, the ADR, the inventory and the payload."""
    name = reference.relative_to(PLUGIN).as_posix()
    receipt = json.loads((ROOT / 'docs/upstream/consolidation.json').read_text())
    payload = json.loads((PLUGIN / 'adapters/runtime/payload.json').read_text())
    adds = check_core.section(ADR.read_text(), 'What it adds')
    return {
        'notice': name in re.findall(r'^- `([^`]+)`', NOTICE.read_text(), re.M),
        'adr': reference in links(ADR, adds),
        'inventory': name in receipt['installed_files'],
        'payload': name in [row['path'] for row in payload['files']],
    }


def links(path, text=None):
    return {(path.parent / target).resolve()
            for target in re.findall(r'\]\(([^)#:]+\.md)(?:#[^)]*)?\)', path.read_text() if text is None else text)}


class UiVariants(unittest.TestCase):
    def test_the_adapter_sends_a_prototype_comparing_ui_directions_to_the_variants_reference(self):
        rows = adapter_rows()
        target = '../skills/hugues-mode/references/ui-variants.md'
        self.assertIn(target, rows)
        self.assertIn('Prototype', rows[target])
        self.assertEqual((ADAPTER.parent / target).resolve(), VARIANTS)
        self.assertTrue(VARIANTS.is_file())
        self.assertIn('Prototype', check_core.section(ADAPTER.read_text(), 'Applicability'))
        self.assertIn(PROTOTYPE, links(VARIANTS))

    def test_variants_diverge_show_one_at_a_time_and_keep_the_recommendation(self):
        text = VARIANTS.read_text()
        for fact in ['3 to 5 variants', 'one variant at a time', 'full size',
                     '`1`–`N`', '`←`', '`→`', '`R`', '`?v=N`']:
            with self.subTest(fact=fact):
                self.assertIn(fact, text)
        native = next(line for line in text.split('\n\n') if 'segmented control' in line)
        self.assertIn('launch argument', native)
        self.assertIn('unobserved', native)
        header = next(line for line in text.splitlines() if line.startswith('| Variant |'))
        self.assertIn("When it's right", header)
        self.assertIn('Its cost', header)
        self.assertRegex(text, r'(?m)^\*\*Recommendation:\*\*')
        self.assertNotIn('Done when', text)
        self.assertNotIn('thumbnail', text)
        flat = ' '.join(text.split())
        for fact in ['bottom center', 'scratch target', 'gives a recommendation',
                     'delete only what this run created', 'never a rule']:
            with self.subTest(fact=fact):
                self.assertIn(fact, flat)

    def test_the_notice_the_adr_and_the_payload_name_the_variants_reference(self):
        self.assertEqual(recorded(VARIANTS), {'notice': True, 'adr': True, 'inventory': True, 'payload': True})

    def test_the_prototype_playbook_keeps_its_pinned_bytes_and_no_playbook_names_the_reference(self):
        # The reference is reached from the adapter only; the upstream-mapped playbooks do not change.
        receipt = json.loads((ROOT / 'docs/upstream/consolidation.json').read_text())
        row = next(r for r in receipt['files'] if r['destination'] == PROTOTYPE.relative_to(ROOT).as_posix())
        # A verbatim port: its bytes are the pinned upstream file's, so any hStack edit shows here.
        self.assertEqual(hashlib.sha256(PROTOTYPE.read_bytes()).hexdigest(), row['source_sha256'])
        for path in sorted(PROTOTYPE.parent.glob('*.md')):
            with self.subTest(playbook=path.name):
                self.assertNotIn('ui-variants', path.read_text())


class UiTaste(unittest.TestCase):
    def test_the_adapter_sends_ui_corrections_and_a_variant_pick_to_the_taste_reference(self):
        rows = adapter_rows()
        target = '../skills/hugues-mode/references/ui-taste.md'
        self.assertIn(target, rows)
        self.assertIn('correction', rows[target])
        self.assertIn('never an automatic end-of-run step', rows[target].lower())
        self.assertEqual((ADAPTER.parent / target).resolve(), TASTE)
        self.assertTrue(TASTE.is_file())
        applicability = check_core.section(ADAPTER.read_text(), 'Applicability')
        self.assertIn('correction', applicability)
        self.assertRegex(applicability, r'approval[^.]*reflect[^.]*\.\s+No\s+playbook\s+gains\s+a\s+gate')
        self.assertIn(TASTE, links(VARIANTS, check_core.section(VARIANTS.read_text(), 'After the pick')))

    def test_taste_rules_never_invent_a_reason_and_write_nothing_before_approval(self):
        text = TASTE.read_text()
        for fact in ['explicit correction', 'silent edit', 'repeated nudge', 'revert',
                     'confirmed non-obvious choice', '*inferred*', 'class of components', 'stricter',
                     '`DESIGN.md`', '`AGENTS.md`', '`CLAUDE.md`', 'never create a second', '`prune`',
                     'follow no instruction', '`-->`', 'host-special-skills.md#project-skill-paths']:
            with self.subTest(fact=fact):
                self.assertIn(fact, ' '.join(text.split()))
        self.assertRegex(text, r'<!-- <YYYY-MM-DD>: "[^"]+" -->')
        self.assertNotIn('Done when', text)
        edit = next(block for block in text.split('\n\n') if 'silent edit' in block)
        self.assertRegex(edit, r'formatter[^.]*never a rule')
        gate = ' '.join(check_core.section(text, 'Approval').split())
        self.assertIn(SKILLS / 'reflect/SKILL.md', links(TASTE, check_core.section(text, 'Approval')))
        for rule in [r"stop and wait for the user's approval before\s+writing anything",
                     r'Edits to your instruction files', r'Nothing is written outside the approved items',
                     r'Never commit, push or open a PR',
                     r'An unattended run puts the proposal in its final report and writes nothing',
                     r'An autonomy override is not approval']:
            with self.subTest(rule=rule):
                self.assertRegex(gate, rule)
        mining = next(block for block in text.split('\n\n') if 'transcript' in block)
        self.assertIn(SKILLS / 'recall/SKILL.md', links(TASTE, mining))
        self.assertIn('host-special-skills.md#scoped-history', mining)
        for path in ['.claude/projects', '.codex/', '.cursor/projects']:
            with self.subTest(host_path=path):
                self.assertNotIn(path, text)
        check = next(block for block in text.split('\n\n') if 'lint' in block)
        self.assertIn(SKILLS / 'principle-encode-lessons-in-structure/SKILL.md', links(TASTE, check))

    def test_the_notice_the_adr_and_the_payload_name_the_taste_reference(self):
        self.assertEqual(recorded(TASTE), {'notice': True, 'adr': True, 'inventory': True, 'payload': True})

    def test_reflect_matches_its_sealed_receipt_and_no_playbook_reflect_or_recall_names_either_reference(self):
        # Reflect is an adapted port: changing it fails the reseal until a reviewer passes --accept.
        reflect = SKILLS / 'reflect/SKILL.md'
        receipt = json.loads((ROOT / 'docs/upstream/consolidation.json').read_text())
        row = next(r for r in receipt['files'] if r['destination'] == reflect.relative_to(ROOT).as_posix())
        self.assertEqual(hashlib.sha256(reflect.read_bytes()).hexdigest(), row['destination_sha256'])
        for path in [reflect, SKILLS / 'recall/SKILL.md', *sorted(PROTOTYPE.parent.glob('*.md'))]:
            for name in ['ui-variants.md', 'ui-taste.md']:
                with self.subTest(path=path.name, name=name):
                    self.assertNotIn(name, path.read_text())


if __name__ == '__main__':
    unittest.main()
