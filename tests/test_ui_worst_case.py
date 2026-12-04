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
WORST_CASE = REFERENCES / 'ui-worst-case.md'
REVIEW = REFERENCES / 'mobile-review.md'
NOTICE = PLUGIN / 'adapters/ui-LICENSE'
ADR = ROOT / 'docs/adr/0008-ui-craft-adapter-from-emilkowalski-skills.md'
WEB_SYNTAX = ['overflow-wrap', 'min-width', 'flex-shrink', 'minmax(', 'text-overflow', 'line-height',
              'tabular-nums', 'Intl.', '<img', 'aspect-ratio', '@font-face', 'size-adjust', 'inline-grid',
              'visibility:', 'scrollbar-gutter', 'svh', 'dvh', '100vw', 'hadRecentInput', '?data=', 'iframe']
WEB_WORDS = r'\b(?:CSS|DOM|HTML|React|JSX|[Bb]rowsers?)\b'
NATIVE_API = (r'\b(?:layoutPriority|truncationMode|monospacedDigit|lineLimit|fixedSize|redacted|ZStack|'
              r'dynamicTypeSize|layoutDirection|launchArguments|simctl|TextOverflow|Modifier|maxLines|'
              r'fontFeatureSettings|pluralStringResource|PreviewParameter\w*|BreakIterator|'
              r'clearAndSetSemantics|ContentScale|isPseudoLocalesEnabled|screenrecord|adb|'
              r'minimumScaleFactor|softWrap|TextAutoSize|BasicText)\b')
NATIVE_PLATFORMS = r'\b(?:SwiftUI|UIKit|Swift|Compose|Jetpack|Kotlin|Android|iOS|Xcode|Simulator)\b'
# Each value copied from emilkowalski/skills, web.dev or a platform's documentation, and the one file allowed to hold it.
THRESHOLDS = {
    r'1,000\+': 'skills/hugues-mode/references/ui-worst-case.md',
    r'\b320 px': 'skills/hugues-mode/references/ui-worst-case.md',
    r'\b200%': 'skills/hugues-mode/references/ui-worst-case.md',
    r'(?<![–-])\b500 ms': 'skills/hugues-mode/references/ui-worst-case.md',
    r'(?i)font.?scale (?:= )?2(?:\.0|f)\b': 'skills/hugues-mode/references/ui-worst-case.md',
}


class UiWorstCase(unittest.TestCase):
    def test_the_adapter_names_the_worst_case_reference_and_it_ships(self):
        table = check_core.section(ADAPTER.read_text(), 'Which reference')
        rows = [line.split('|') for line in table.splitlines() if line.startswith('| ')]
        named = [cells for cells in rows
                 if '[Worst-case data](../skills/hugues-mode/references/ui-worst-case.md)' in cells[2]]
        self.assertEqual(len(named), 1, table)
        for need in ['empty, one and huge', 'right-to-left', 'pseudo-locales', 'content that moves']:
            with self.subTest(need=need):
                self.assertIn(need, named[0][1])
        self.assertEqual((ADAPTER.parent / '../skills/hugues-mode/references/ui-worst-case.md').resolve(), WORST_CASE)
        self.assertTrue(WORST_CASE.is_file())

    def test_the_neutral_half_holds_the_method_the_catalog_the_truncation_policy_and_the_report(self):
        text = WORST_CASE.read_text()
        rules = section(WORST_CASE, 'Rules')
        for rule in ['"no limit found"', 'a long value a real user could still enter', 'at its boundary',
                     'never the component', 'across the first rows', '**Empty**', '**One**', '**Huge**',
                     'A screen with no empty state is a finding', 'regression test']:
            with self.subTest(rule=rule):
                self.assertIn(rule, rules)
        catalog = check_core.section(text, 'Catalog')
        rows = {cells[1].strip(): cells[2] for cells in (line.split('|') for line in catalog.splitlines())
                if len(cells) > 3 and cells[1].strip() not in ('Category', '---')}
        self.assertEqual(list(rows), ['Names', 'Identifiers', 'Labels and copy', 'Numbers', 'Collections',
                                      'Time', 'Media', 'States', 'Environment'])
        for condition in ['smallest width', 'largest text size', 'dark', 'right-to-left', 'touch',
                          'pseudo-locale']:
            with self.subTest(condition=condition):
                self.assertIn(condition, rows['Environment'].lower())
        self.assertIn('Hostile', rows['Labels and copy'])
        policy = check_core.section(text, 'Truncate, wrap or clamp')
        middle = ' '.join(next(item for item in policy.split('\n- ') if '**Middle-truncate**' in item).split())
        # Emails that share a domain differ at the start, so they are no example of middle truncation.
        self.assertNotIn('email', middle)
        for part in ['start and end both carry meaning', 'file names', 'paths', 'hashes']:
            with self.subTest(middle=part):
                self.assertIn(part, middle)
        policy = ' '.join(policy.split())
        for line in ['**Numbers stay whole.**', 'no room', 'compact form', 'never an ellipsis']:
            with self.subTest(policy=line):
                self.assertIn(line, policy)
        report = section(WORST_CASE, 'Report')
        for part in ['**Broken**', '**Ugly**', '**Fragile**', '**What held up**', 'observed', 'inferred']:
            with self.subTest(report=part):
                self.assertIn(part, report)

    def test_content_that_moves_fixes_causes_and_proves_them_with_a_recording(self):
        moves = section(WORST_CASE, 'Content that moves')
        for rule in ['**Fix the cause.**', 'Never hide, fade or delay the content', 'asked for', 'lands late',
                     'unless the scroll position is held', '**Measure, then watch the recording.**', 'Submit',
                     '"Saving…"', '| # | Severity | Where | What moved | Cause | Fix | Before and after |',
                     '**Mis-tap**', '**Jump**', '**Jitter**',
                     "[control-ui](../../control-ui/SKILL.md#cdp-capabilities)'s layout shift inspection",
                     'no layout-shift API', 'screen recording']:
            with self.subTest(rule=rule):
                self.assertIn(rule, moves)
        # Animating a change the user asked for is the motion rules' call; this section owns unasked-for movement,
        # and the motion rules name a hidden layout jump as a removal hazard, so both pages keep it a defect.
        self.assertIn('nobody asked for', moves)
        self.assertIn('[UI motion](ui-motion.md#should-it-animate)', moves)
        self.assertIn('[UI motion](ui-motion.md#removing-motion)', moves)

    def test_the_native_table_gives_each_need_a_swiftui_and_a_compose_answer(self):
        table = check_core.section(WORST_CASE.read_text(), 'Native')
        # API names were read in the documentation; no recipe was run on a target, and the page says so.
        self.assertIn('No recipe here has been run on a target.', ' '.join(table.split()))
        rows = [[cell.strip() for cell in line.split('|')[1:-1]] for line in table.splitlines()
                if line.startswith('| ')]
        self.assertEqual(rows[0], ['Need', 'SwiftUI', 'Compose'])
        rows = rows[2:]
        self.assertGreater(len(rows), 10)
        for need, swiftui, compose in rows:
            with self.subTest(need=need):
                self.assertTrue(swiftui and compose)
        swiftui = ' '.join(row[1] for row in rows)
        compose = ' '.join(row[2] for row in rows)
        for name in ['`.layoutPriority(1)`', '`.truncationMode(.middle)`', '`.monospacedDigit()`',
                     'String Catalog', '`#Preview', 'launch argument', '.accessibility5)', 'Double-Length',
                     'Accented', 'Tall', 'Bounded String', 'Right-to-Left Pseudolanguage With Right-to-Left Strings',
                     '`.fixedSize(horizontal: true, vertical: false)`', '`.minimumScaleFactor`']:
            with self.subTest(swiftui=name):
                self.assertIn(name, swiftui)
        for name in ['`Modifier.weight(1f)`', '`maxLines`', '= "tnum"', '`pluralStringResource(',
                     '`@PreviewParameter`', '`TextOverflow.MiddleEllipsis`', 'font scale 2.0', '`en-XA`',
                     '`ar-XB`', 'developer options', 'restart the device', '`softWrap = false`',
                     '`TextAutoSize.StepBased()`']:
            with self.subTest(compose=name):
                self.assertIn(name, compose)
        middle = next(row[2] for row in rows if '`TextOverflow.MiddleEllipsis`' in row[2])
        self.assertIn('single line', middle)
        # Giving the text first claim on the room does not stop an image being squeezed: separate rows.
        squeezed = next(row for row in rows if '`.frame(width:height:)`' in row[1])
        self.assertNotIn('layoutPriority', squeezed[1])
        self.assertNotIn('weight', squeezed[2])

    def test_each_platform_keeps_its_syntax_in_its_own_section(self):
        text = WORST_CASE.read_text()
        headings = re.findall(r'^## (.+)$', text, re.M)
        self.assertEqual(headings[-2:], ['Native', 'Web'])
        neutral = text.split('\n## Native\n')[0]
        native = check_core.section(text, 'Native')
        web = check_core.section(text, 'Web')
        for token in WEB_SYNTAX:
            with self.subTest(token=token):
                self.assertNotIn(token, neutral)
                self.assertNotIn(token, native)
                self.assertIn(token, web)
        self.assertEqual(re.findall(WEB_WORDS, neutral + native), [])
        self.assertEqual(re.findall(NATIVE_API, neutral + web), [])
        self.assertEqual(re.findall(NATIVE_PLATFORMS, neutral + web), [])
        self.assertGreater(len(re.findall(NATIVE_API, native)), 15)

    def test_the_web_block_names_what_layout_shift_measurement_misses(self):
        web = section(WORST_CASE, 'Web')
        for fact in ['within 500 ms of a tap, click or key press', 'left out of the CLS score', 'still reported',
                     'Scrolls, drags and pinch-zoom are not recent input', 'judge each one',
                     'Movement by `transform` is not a shift', 'grows without moving', 'inside an iframe',
                     'at most five', 'Chrome 77', 'Firefox and Safari do not', 'cannot cover them',
                     "[control-ui](../../control-ui/SKILL.md#cdp-capabilities)", 'a trace with screenshots',
                     'Watch the recording']:
            with self.subTest(fact=fact):
                self.assertIn(fact, web)
        window = next(item for item in web.split('- ') if 'within 500 ms' in item)
        self.assertNotIn('hover', window)
        self.assertIn('default font size', web)

    def test_each_web_row_names_one_cause(self):
        rows = [line for line in check_core.section(WORST_CASE.read_text(), 'Web').splitlines()
                if line.startswith('| ')]
        for pair in [('bold', 'border'), ('dvh', '100vw')]:
            with self.subTest(pair=pair):
                self.assertEqual([row for row in rows if all(word in row for word in pair)], [])
                self.assertTrue(all(any(word in row for row in rows) for word in pair))

    def test_the_worst_case_switch_and_fixtures_stay_out_of_release_builds(self):
        rules = section(WORST_CASE, 'Rules')
        for rule in ['build-time flag', 'a release build holds neither', 'Check one release build']:
            with self.subTest(rule=rule):
                self.assertIn(rule, rules)
        table = check_core.section(WORST_CASE.read_text(), 'Native')
        running = next(line.split('|') for line in table.splitlines() if line.startswith('| The fixture in the running app |'))
        self.assertIn('`#if DEBUG`', running[2])
        self.assertIn('`debug` source set', running[3])
        web = section(WORST_CASE, 'Web')
        for part in ['`?data=worst`', 'production bundle drops', 'search the production bundle']:
            with self.subTest(web=part):
                self.assertIn(part, web)

    def test_each_worst_case_value_has_one_home(self):
        tap_window = r'(?<![–-])\b500 ms'
        self.assertIn(tap_window, THRESHOLDS)
        self.assertIsNone(re.search(tap_window, '| Modal, drawer, sheet | 200–500 ms |'))
        self.assertIsNotNone(re.search(tap_window, 'within 500 ms of a tap'))
        texts = {path.relative_to(PLUGIN).as_posix(): path.read_text(errors='ignore')
                 for path in PLUGIN.rglob('*') if path.is_file() and '__pycache__' not in path.parts
                 and path.name != 'payload.json'}
        for pattern, home in THRESHOLDS.items():
            with self.subTest(value=pattern):
                self.assertEqual({name for name, text in texts.items() if re.search(pattern, text)}, {home})

    def test_no_playbook_and_no_control_skill_names_the_worst_case_reference(self):
        # The adapter page and the review lens reach it; the upstream-mapped playbooks and control-ui stay as they are.
        paths = sorted((PLUGIN / 'skills/hugues-mode/playbooks').glob('*.md'))
        paths += sorted((PLUGIN / 'skills/control-ui').rglob('*.md'))
        self.assertGreater(len(paths), 10)
        for path in paths:
            with self.subTest(path=path.relative_to(PLUGIN).as_posix()):
                self.assertNotIn('ui-worst-case', path.read_text())

    def test_the_mobile_review_lens_has_a_worst_case_data_row(self):
        rows = [line for line in REVIEW.read_text().splitlines() if line.startswith('| Worst-case data |')]
        self.assertEqual(len(rows), 1)
        for scenario in ['data boundary', 'Empty, One and Huge', 'accessibility text size',
                         'right-to-left pseudo-locale', 'smallest supported', 'Broken, Ugly or Fragile',
                         'recording', 'not a screenshot', '[Worst-case data](ui-worst-case.md)']:
            with self.subTest(scenario=scenario):
                self.assertIn(scenario, rows[0])

    def test_the_notice_lists_the_worst_case_reference_and_its_review_row(self):
        adapted = re.findall(r'^- (.+)$', NOTICE.read_text(), re.M)
        self.assertIn('`skills/hugues-mode/references/ui-worst-case.md`', adapted)
        self.assertIn('`skills/hugues-mode/references/mobile-review.md`, its Worst-case data row', adapted)
        adr = check_core.section(ADR.read_text(), 'What it adds')
        self.assertIn('(../../plugin/skills/hugues-mode/references/ui-worst-case.md)', adr)
        self.assertIn('Worst-case data row', adr)
        # The source stops after its report; hStack lets the playbook decide, so a run never waits on the user.
        wrong = section(ADR, 'What the source gets wrong, and hStack does not copy')
        self.assertIn('**Report, then stop.**', wrong)
        self.assertIn('Never Block on the Human', wrong)


def section(path, heading):
    """A section's prose with its line wrapping undone, so a phrase can span a wrapped line."""
    return ' '.join(check_core.section(path.read_text(), heading).split())


if __name__ == '__main__':
    unittest.main()
