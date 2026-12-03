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


if __name__ == '__main__':
    unittest.main()
