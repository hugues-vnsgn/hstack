import json
from pathlib import Path
import re
import sys
import unittest

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'scripts'))
import check_core

PLUGIN = ROOT / 'plugin'
ROUTER = PLUGIN / 'skills/hugues-mode/SKILL.md'
ADAPTER = PLUGIN / 'adapters/ui.md'
REFERENCES = PLUGIN / 'skills/hugues-mode/references'
REVIEW = REFERENCES / 'mobile-review.md'
NOTICE = PLUGIN / 'adapters/ui-LICENSE'
CORE = REFERENCES / 'ui-motion.md'
WEB = REFERENCES / 'ui-motion-web.md'
WEB_SYNTAX = ['cubic-bezier', '@starting-style', '@media', '@property', 'transform-origin', 'will-change',
              'transition:', 'clip-path', 'translate(', 'translateY', 'requestAnimationFrame', '.animate(',
              'MotionConfig', 'visualDuration', 'motion/react', 'setState', 'useState', 'ref.current',
              'prefers-reduced-motion', ':hover', ':active', 'touch-action', 'px/ms']
WEB_WORDS = r'\b(?:CSS|DOM|React|JSX|WAAPI|[Bb]rowsers?)\b'
NATIVE_API = (r'\b(?:withAnimation|DragGesture|predictedEnd\w+|accessibilityReduceMotion|tracksVelocity|'
              r'interpolatingSpring|dampingFraction|Animatable|VelocityTracker|splineBasedDecay|animateTo|'
              r'animateDecay|initialVelocity|snapTo|MotionDurationScale|pointerInput)\b')
NATIVE_PLATFORMS = r'\b(?:SwiftUI|UIKit|Swift|Compose|Jetpack|Kotlin|Android|iOS)\b'
# Each value copied from emilkowalski/skills or a library, and the one file allowed to hold it.
THRESHOLDS = {
    r'100\+': 'skills/hugues-mode/references/ui-motion.md',
    r'100\s*[–-]\s*160 ms': 'skills/hugues-mode/references/ui-motion.md',
    r'125\s*[–-]\s*200 ms': 'skills/hugues-mode/references/ui-motion.md',
    r'150\s*[–-]\s*250 ms': 'skills/hugues-mode/references/ui-motion.md',
    r'200\s*[–-]\s*500 ms': 'skills/hugues-mode/references/ui-motion.md',
    r'\b300 ms': 'skills/hugues-mode/references/ui-motion.md',
    r'0\.95\s*[–-]\s*0\.97': 'skills/hugues-mode/references/ui-motion.md',
    r'30\s*[–-]\s*80 ms': 'skills/hugues-mode/references/ui-motion.md',
    r'\b10 px\b': 'skills/hugues-mode/references/ui-motion.md',
    r'16\.7 ms': 'skills/hugues-mode/references/ui-motion.md',
    r'0\.4 px/ms': 'skills/hugues-mode/references/ui-motion-web.md',
    r'\b25%': 'skills/hugues-mode/references/ui-motion-web.md',
    r'0\.1 and 0\.3': 'skills/hugues-mode/references/ui-motion-web.md',
    r'0\.32, 0\.72, 0, 1': 'skills/hugues-mode/references/ui-motion-web.md',
    r'0\.23, 1, 0\.32, 1': 'skills/hugues-mode/references/ui-motion-web.md',
    r'\b44 pt\b': 'skills/hugues-mode/references/mobile-review.md',
    r'\b48 dp\b': 'skills/hugues-mode/references/mobile-review.md',
}


class UiAdapter(unittest.TestCase):
    def test_router_routes_ui_work_to_the_adapter_beside_the_mobile_routes(self):
        lines = check_core.section(ROUTER.read_text(), 'Playbooks').splitlines()
        mobile = next(i for i, line in enumerate(lines) if line.startswith('- **Mobile routes.**'))
        route = lines[mobile + 1] if mobile + 1 < len(lines) else ''
        self.assertTrue(route.startswith('- **UI route.**'), route)
        self.assertIn('[UI adapter](../../adapters/ui.md)', route)
        self.assertTrue((ROUTER.parent / '../../adapters/ui.md').resolve().is_file())

    def test_every_reference_the_adapter_names_ships_and_leads_back_to_the_core_rules(self):
        table = check_core.section(ADAPTER.read_text(), 'Which reference')
        rows = [line for line in table.splitlines()
                if line.startswith('| ') and not line.startswith(('| Need', '| ---'))]
        named = [target for row in rows for target in re.findall(r'\]\(([^)#]+)(?:#[^)]*)?\)', row.split('|')[2])]
        self.assertEqual(len(rows), len(named))
        for target in named:
            path = (ADAPTER.parent / target).resolve()
            with self.subTest(target=target):
                self.assertTrue(path.is_file())
                self.assertTrue(path.is_relative_to(PLUGIN))
        self.assertEqual(named[:5], [
            '../skills/hugues-mode/references/ui-motion.md',
            '../skills/hugues-mode/references/ui-motion-web.md',
            '../skills/swift-best-practices/references/swiftui.md',
            '../skills/kotlin-best-practices/references/android-compose.md',
            '../skills/hugues-mode/references/mobile-review.md'])
        core = (ADAPTER.parent / named[0]).resolve()
        for target in named[1:5]:
            path = (ADAPTER.parent / target).resolve()
            links = [(path.parent / link).resolve()
                     for link in re.findall(r'\]\(([^)#:]+\.md)(?:#[^)]*)?\)', path.read_text())]
            with self.subTest(back=target):
                self.assertIn(core, links)
        row = next(line for line in REVIEW.read_text().splitlines() if line.startswith('| Motion, touch and keyboard |'))
        for scenario in ['Interrupt', 'fling', 'slow drag', 'Reduce Motion', 'animation scale 0',
                         'haptic', 'never the only feedback', 'keyboard', 'recording']:
            with self.subTest(scenario=scenario):
                self.assertIn(scenario, row)

    def test_the_source_notice_ships_in_the_payload_and_names_the_adapted_files(self):
        self.assertTrue(NOTICE.is_file())
        text = NOTICE.read_text()
        for clause in ['https://github.com/emilkowalski/skills', 'f2a50de', 'MIT License',
                       'Copyright (c) 2026 Emil Kowalski',
                       'The above copyright notice and this permission notice shall be included in all\n'
                       'copies or substantial portions of the Software.',
                       'THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND']:
            with self.subTest(clause=clause):
                self.assertIn(clause, text)
        adapted = re.findall(r'^- `([^`]+)`', text, re.M)
        self.assertIn('skills/hugues-mode/references/ui-motion.md', adapted)
        self.assertIn('skills/hugues-mode/references/ui-motion-web.md', adapted)
        for name in adapted:
            with self.subTest(adapted=name):
                self.assertTrue((PLUGIN / name).is_file())
        name = NOTICE.relative_to(PLUGIN).as_posix()
        receipt = json.loads((ROOT / 'docs/upstream/consolidation.json').read_text())
        payload = json.loads((PLUGIN / 'adapters/runtime/payload.json').read_text())
        self.assertIn(name, receipt['installed_files'])
        self.assertIn(name, [row['path'] for row in payload['files']])
        self.assertIn('[ui-LICENSE](ui-LICENSE)', ADAPTER.read_text())
        self.assertIn('(plugin/adapters/ui-LICENSE)', (ROOT / 'README.md').read_text())

    def test_no_motion_spring_drops_velocity_or_its_visual_duration(self):
        # emilkowalski/skills gestures/SKILL.md line 69 at f2a50de: Motion ignores the velocity next to `duration`.
        source = "else animate(y, 0, { type: 'spring', duration: 0.5, bounce: 0.2, velocity: info.velocity.y });"
        self.assertEqual(len(unsafe_springs(source)), 1)
        # Motion skips a `visualDuration` given without `bounce` and runs its default physics.
        self.assertEqual(len(unsafe_springs('transition={{ type: "spring", visualDuration: 0.3 }}')), 1)
        self.assertEqual(unsafe_springs('transition={{ type: "spring", visualDuration: 0.3, bounce: 0 }}'), [])
        offenders = {}
        for path in sorted(PLUGIN.rglob('*')):
            if path.is_file() and '__pycache__' not in path.parts:
                text = path.read_text(errors='ignore')
                found = unsafe_springs(text)
                if found or 'duration: 0.5, bounce: 0.2, velocity' in text:
                    offenders[path.relative_to(PLUGIN).as_posix()] = found
        self.assertEqual(offenders, {})
        web = ' '.join(WEB.read_text().split())
        for rule in ['**A spring that must carry gesture velocity uses `visualDuration` and `bounce` on Motion 14.12.0 or later, never `duration`.**',
                     'Check the installed version first.', 'Always set `bounce`, 0 included.']:
            with self.subTest(rule=rule):
                self.assertIn(rule, web)
        self.assertNotIn('11.12.0 and later', web)
        self.assertRegex(web, r'\{ type: "spring", visualDuration: [\d.]+, bounce: [\d.]+, velocity: info\.velocity\.y \}')

    def test_the_neutral_rules_hold_no_web_syntax_and_the_web_recipes_hold_no_native_code(self):
        neutral = CORE.read_text()
        for token in WEB_SYNTAX:
            with self.subTest(neutral=token):
                self.assertNotIn(token, neutral)
        self.assertEqual(re.findall(WEB_WORDS, neutral), [])
        self.assertEqual(re.findall(NATIVE_API, neutral), [])
        web = WEB.read_text()
        self.assertEqual(re.findall(NATIVE_API, web), [])
        self.assertEqual(re.findall(NATIVE_PLATFORMS, web), [])

    def test_each_copied_threshold_has_one_home(self):
        texts = {path.relative_to(PLUGIN).as_posix(): path.read_text(errors='ignore')
                 for path in PLUGIN.rglob('*') if path.is_file() and '__pycache__' not in path.parts
                 and path.name != 'payload.json'}
        for pattern, home in THRESHOLDS.items():
            with self.subTest(threshold=pattern):
                self.assertEqual({name for name, text in texts.items() if re.search(pattern, text)}, {home})

    def test_no_playbook_routes_to_the_ui_adapter(self):
        # The router line is the one entry point, so the upstream-mapped playbooks stay unchanged.
        for path in sorted((PLUGIN / 'skills/hugues-mode/playbooks').glob('*.md')):
            text = path.read_text()
            for name in ['adapters/ui.md', 'ui-motion', 'ui-LICENSE']:
                with self.subTest(playbook=path.name, name=name):
                    self.assertNotIn(name, text)


def unsafe_springs(text):
    """Motion spring literals that set a time-based `duration`, or a `visualDuration` with no `bounce`."""
    return [literal for literal in re.findall(r'\{[^{}]*\}', text)
            if re.search(r'''\btype\s*:\s*['"]spring['"]''', literal)
            and (re.search(r'(?<![\w$])duration\s*:', literal)
                 or re.search(r'\bvisualDuration\s*:', literal) and not re.search(r'\bbounce\s*:', literal))]
